//! Readonly classes: declarations, `new`, property reads, methods and method calls
//! (P2R-130 to P2R-137).

use std::collections::HashSet;

use heck::ToSnakeCase;
use mago_codex::ttype::union::TUnion;
use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;
use mago_syntax::walker::Walker;

use super::control::emit;
use super::functions::BodyOf;
use super::members::{self, MemberForm, ModifierKind};
use super::parameters::{
    DefaultValue, ModifierFault, Name, ParameterForm, ParameterList, SUPERGLOBALS,
};
use super::variables::THIS;
use super::{Converter, Mode, ParameterSignature, Signature, helpers, laravel_data, lists, nulls};
use crate::names;
use crate::printer::{self, RExpr};
use crate::types::{self, RustType};

/// A class of the file (P2R-130, P2R-140).
pub(super) struct ClassInfo {
    /// The lowercase PHP name, by which every use finds it (P2R-131).
    pub(super) key: Vec<u8>,
    pub(super) rust_name: String,
    /// The promoted constructor parameters, which are the first properties and the
    /// parameters of `new`, in source order (P2R-133).
    pub(super) fields: Vec<ParameterSignature>,
    /// The properties the class body declares, each with the Rust text of its default,
    /// after `fields` in the struct (P2R-140).
    declared: Vec<(ParameterSignature, String)>,
    /// The properties a readonly class declares in its body, which the constructor's body
    /// sets, after `fields` in the struct (P2R-840).
    derived: Vec<ParameterSignature>,
    /// False when a constructor parameter was refused, so `new` cannot check its
    /// arguments against `fields`.
    complete: bool,
    /// True when the class itself has a property that can change (P2R-141).
    writable: bool,
    /// True for a changing type: a value of it is never copied (P2R-141, P2R-145).
    pub(super) changing: bool,
    pub(super) methods: Vec<MethodInfo>,
    /// The lowercase names of its private wrappers of `preg_replace`, which convert at
    /// each call and have no method in Rust (P2R-570).
    pub(super) wrappers: Vec<Vec<u8>>,
    /// True for the methods and constants of an enum, which has no struct or `new`
    /// (P2R-155).
    pub(super) is_enum: bool,
    /// The template arguments K and V of `ArrayAccess`, for a class that implements it
    /// (P2R-220).
    pub(super) array_access: Option<(TUnion, TUnion)>,
    /// The input's own interfaces it implements, in the order of `implements` (P2R-371).
    pub(super) interfaces: Vec<usize>,
    /// True for a class that extends Spatie's `Data`, whose request hooks are left out
    /// (P2R-350, P2R-380).
    data: bool,
    /// True for an Eloquent model, a struct of its columns with no `impl` block (P2R-401).
    pub(super) model: bool,
    /// The rules of an app's form request, each key with the Rust of its rules, read from
    /// `rules()` (P2R-715); `None` for any other class.
    pub(super) form: Option<Vec<(String, Vec<String>)>>,
    /// The headers an app's middleware sets, each name with the Rust of its value, read
    /// from `handle()` (P2R-717); `None` for any other class.
    pub(super) middleware: Option<Vec<(String, String)>>,
    /// The resource of an app's JSON resource class (P2R-719); `None` for any other class.
    pub(super) resource: Option<super::resources::Resource>,
    pub(super) constants: Vec<ConstantInfo>,
    /// The PHP names of the constants it declares that were refused, whose reads stop
    /// without a second problem.
    pub(super) refused_constants: Vec<Vec<u8>>,
}

impl ClassInfo {
    pub(super) fn new(key: Vec<u8>, rust_name: String, is_enum: bool) -> Self {
        Self {
            key,
            rust_name,
            fields: Vec::new(),
            declared: Vec::new(),
            derived: Vec::new(),
            complete: true,
            writable: false,
            changing: false,
            methods: Vec::new(),
            wrappers: Vec::new(),
            is_enum,
            array_access: None,
            interfaces: Vec::new(),
            data: false,
            model: false,
            form: None,
            middleware: None,
            resource: None,
            constants: Vec::new(),
            refused_constants: Vec::new(),
        }
    }

    /// The type of `$this` in a method: the struct, or the enum (P2R-155).
    pub(super) fn own_type(&self) -> RustType {
        if self.is_enum {
            RustType::Enum(self.rust_name.clone())
        } else {
            RustType::Class(self.rust_name.clone())
        }
    }
}

pub(super) struct MethodInfo {
    /// The lowercase PHP name: PHP method names ignore letter case (P2R-131).
    pub(super) key: Vec<u8>,
    /// The PHP name as written, which a route of an app names exactly (P2R-711).
    pub(super) php_name: Vec<u8>,
    /// True for a method without `private` or `protected` (P2R-711).
    pub(super) public: bool,
    /// The parameters without `$this`.
    pub(super) signature: Signature,
    /// `Mut` for a method that changes its object, `&mut self` (P2R-143).
    pub(super) self_mode: Mode,
    /// A static method has no `self` (P2R-152).
    pub(super) is_static: bool,
    /// The positions of the parameters that K or V of `ArrayAccess` types (P2R-220).
    templated: Vec<usize>,
}

/// A constant of a class or enum (P2R-156).
pub(super) struct ConstantInfo {
    /// The PHP name: PHP constant names keep their letter case.
    php_name: Vec<u8>,
    rust_name: String,
    ty: RustType,
    /// The `pub const` line in the `impl` block.
    line: String,
    /// The value of an int constant, which P2R-50 knows as it knows a literal.
    known: Option<i64>,
    /// The value of a string constant, which a pattern reads (P2R-260).
    text: Option<String>,
    /// True for a string map constant, a slice of pairs that only `strtr` reads (P2R-281).
    pairs: bool,
    /// True for a string list constant, an array that only a `foreach` reads (P2R-820).
    list: bool,
}

impl Converter<'_> {
    /// Registers the name of every top-level readonly class, so a type can name one before
    /// its members are read (P2R-131).
    pub(super) fn register_class_names(&mut self, program: &Program<'_>) {
        for statement in program.statements.iter() {
            let Statement::Class(declaration) = statement else {
                continue;
            };
            // An exception class of the input takes no struct (P2R-390).
            if self.exception_index(declaration).is_some() {
                continue;
            }
            let Some(rust_name) = self.declared_type_name(&declaration.name, "class") else {
                continue;
            };
            if self
                .type_names
                .values()
                .any(|ty| matches!(ty, RustType::Enum(n) | RustType::Class(n) if *n == rust_name))
            {
                self.refuse(
                    &declaration.name,
                    format!("{rust_name} is already the Rust name of an enum or class (P2R-131)"),
                );
                continue;
            }
            let key = self.name_key(&declaration.name, declaration.name.value);
            // A form request is the request it validates (P2R-715), and a JSON resource the
            // answer it gives (P2R-719).
            let ty = if self.is_form_request(declaration) {
                RustType::FormRequest(rust_name.clone())
            } else if self.is_resource(declaration) {
                RustType::Response
            } else {
                RustType::Class(rust_name.clone())
            };
            self.type_names.insert(key.clone(), ty);
            let mut class = ClassInfo::new(key, rust_name, false);
            // A model's properties are the columns of its table (P2R-401).
            if let Some(fields) = self.model_fields(&class.key) {
                class.model = true;
                class.fields = fields;
            }
            self.classes.push(class);
        }
    }

    /// Reads the constants of every registered class and enum whose members
    /// `register_class_members` reads, before any signature takes one as a default
    /// (P2R-156, P2R-540).
    pub(super) fn register_class_constants(&mut self, program: &Program<'_>) {
        for statement in program.statements.iter() {
            let (name, members) = match statement {
                Statement::Class(declaration)
                    if self
                        .class_index(declaration)
                        .is_some_and(|index| self.classes[index].model)
                        || self.is_form_request(declaration)
                        || self.is_resource(declaration)
                        || self.is_middleware(declaration) =>
                {
                    continue;
                }
                Statement::Class(declaration) => (&declaration.name, &declaration.members),
                Statement::Enum(declaration) => (&declaration.name, &declaration.members),
                _ => continue,
            };
            let key = self.name_key(name, name.value);
            let Some(index) = self.classes.iter().position(|c| c.key == key) else {
                continue;
            };
            let mut all = self.trait_members(program, members);
            all.extend(members.iter());
            self.constants(&all, index);
        }
    }

    /// Checks every registered class and reads its properties and method signatures,
    /// once the functions are known (P2R-130, P2R-131, P2R-135).
    pub(super) fn register_class_members(&mut self, program: &Program<'_>) {
        // A parameter may not hide a function, of PHP or of an exception constructor (P2R-391).
        let taken: HashSet<String> = self
            .functions
            .values()
            .map(|f| f.rust_name.clone())
            .chain(self.exceptions.iter().filter_map(|c| c.rust_name.clone()))
            .collect();
        for statement in program.statements.iter() {
            let (name, members) = match statement {
                // A model has no members to read but its finders; its checks are its own
                // (P2R-401, P2R-473).
                Statement::Class(declaration)
                    if self
                        .class_index(declaration)
                        .is_some_and(|index| self.classes[index].model) =>
                {
                    self.model_shape(declaration);
                    (&declaration.name, &declaration.members)
                }
                // A form request holds its rules only (P2R-715).
                Statement::Class(declaration) if self.is_form_request(declaration) => {
                    if let Some(index) = self.class_index(declaration) {
                        let rules = self.form_rules(declaration);
                        self.classes[index].form = Some(rules);
                    }
                    continue;
                }
                // A JSON resource holds the object of its `toArray()` (P2R-719).
                Statement::Class(declaration) if self.is_resource(declaration) => {
                    if let Some(index) = self.class_index(declaration) {
                        let key = self.classes[index].key.clone();
                        self.classes[index].resource = self.resource(declaration, &key);
                    }
                    continue;
                }
                // A middleware holds the headers it sets (P2R-717).
                Statement::Class(declaration) if self.is_middleware(declaration) => {
                    if let Some(index) = self.class_index(declaration) {
                        let headers = self.middleware_headers(declaration);
                        self.classes[index].middleware = Some(headers);
                    }
                    continue;
                }
                // A site's middleware converts as any class, in the form of P2R-733.
                Statement::Class(declaration) if self.is_site_middleware(declaration) => {
                    if self.class_index(declaration).is_some() {
                        self.site_middleware_form(declaration);
                        self.class_shape(declaration);
                    }
                    (&declaration.name, &declaration.members)
                }
                Statement::Class(declaration) => {
                    if self.class_index(declaration).is_some() {
                        self.class_shape(declaration);
                    }
                    (&declaration.name, &declaration.members)
                }
                Statement::Enum(declaration) => (&declaration.name, &declaration.members),
                _ => continue,
            };
            let key = self.name_key(name, name.value);
            let Some(index) = self.classes.iter().position(|c| c.key == key) else {
                continue;
            };
            // A model's fields come from its table (P2R-401).
            if let Statement::Class(declaration) = statement
                && !self.classes[index].model
            {
                self.fields(declaration, index);
                self.declared_properties(declaration, index);
            }
            self.method_signatures(name, members, index, &taken);
        }
        self.interface_members(program, &taken);
        for index in 0..self.classes.len() {
            self.check_containment(program, index);
        }
        // A model whose attributes an app's code writes is a changing type, so one object
        // keeps every write, as in PHP (P2R-718).
        if self.app {
            let mut writes = ModelWrites {
                converter: self,
                found: Vec::new(),
            };
            for statement in program.statements.iter() {
                ModelWrites::walk(statement, &mut writes);
            }
            for name in writes.found {
                if let Some(index) = self.class_named(&name).filter(|&i| self.classes[i].model) {
                    self.classes[index].writable = true;
                }
            }
        }
        self.mark_changing();
        self.refuse_nullable_changing(program);
    }

    /// Refuses what a trait holds besides constants, which a later slice converts; the
    /// trait itself writes nothing (P2R-280).
    pub(super) fn check_trait(&mut self, declaration: &Trait<'_>) {
        if let Some(attributes) = declaration.attribute_lists.first() {
            self.refuse(attributes, "attributes are not supported (P2R-07)");
        }
        // PHP rejects a trait with the name of a class-like it has built in, or a name it
        // reserves.
        let key = self.name_key(&declaration.name, declaration.name.value);
        let lower = String::from_utf8_lossy(declaration.name.value).to_ascii_lowercase();
        if self.built_in_classes.contains(&key)
            || super::enums::RESERVED
                .split_whitespace()
                .any(|word| word == lower)
        {
            self.refuse(
                &declaration.name,
                "a trait cannot take a name PHP reserves or the name of a class, interface, enum or trait PHP has built in (P2R-280)",
            );
        }
        // Its constants are checked only where a class or enum copies them, and PHP checks
        // them when it reads the file.
        if !self.used_traits.contains(&key) {
            self.refuse(
                &declaration.name,
                "a trait that no class or enum of the input uses is not supported, because the tool checks its constants only where they are copied (P2R-280)",
            );
        }
        for member in declaration.members.iter() {
            if !matches!(member, ClassLikeMember::Constant(_)) {
                self.refuse(
                    member,
                    "a trait may hold only constants; methods, properties and other traits are not supported yet (P2R-280)",
                );
            }
        }
    }

    /// The members of the traits that `members` use, in the order of the `use` statements,
    /// each trait in its own order (P2R-280). A `use` with a block of conflict rules, and a
    /// trait the input does not declare, stop.
    fn trait_members<'p, 'a>(
        &mut self,
        program: &'p Program<'a>,
        members: &Sequence<'_, ClassLikeMember<'_>>,
    ) -> Vec<&'p ClassLikeMember<'a>> {
        let mut found = Vec::new();
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for member in members.iter() {
            let ClassLikeMember::TraitUse(trait_use) = member else {
                continue;
            };
            if let TraitUseSpecification::Concrete(specification) = &trait_use.specification {
                self.refuse(
                    specification,
                    "a use of a trait with a block of conflict rules is not supported (P2R-280)",
                );
                continue;
            }
            for name in trait_use.trait_names.iter() {
                let key = self.identifier_key(name);
                // PHP takes a trait named twice once, which would copy its constants twice.
                if seen.contains(&key) {
                    self.refuse(
                        name,
                        "a trait named twice in one class or enum is not supported (P2R-280)",
                    );
                    continue;
                }
                seen.push(key.clone());
                let declared = program
                    .statements
                    .iter()
                    .find_map(|statement| match statement {
                        Statement::Trait(declaration)
                            if self.name_key(&declaration.name, declaration.name.value) == key =>
                        {
                            Some(declaration)
                        }
                        _ => None,
                    });
                match declared {
                    Some(declaration) => {
                        self.used_traits.insert(key);
                        found.extend(declaration.members.iter());
                    }
                    None => self.refuse(
                        name,
                        "a use of a trait that the input does not declare is not supported (P2R-280)",
                    ),
                }
            }
        }
        found
    }

    /// Refuses each declared parameter, return and property type that is nullable and
    /// holds a changing type, once the changing types are known (P2R-141).
    fn refuse_nullable_changing(&mut self, program: &Program<'_>) {
        let mut found: Vec<Span> = Vec::new();
        for statement in program.statements.iter() {
            match statement {
                Statement::Function(function) => {
                    if let Some(signature) = self.functions.get(&self.function_key(function)) {
                        self.nullable_in(
                            &function.parameter_list,
                            function.return_type_hint.as_ref(),
                            signature,
                            &mut found,
                        );
                    }
                }
                Statement::Class(declaration) => {
                    let Some(index) = self.class_index(declaration) else {
                        continue;
                    };
                    for member in declaration.members.iter() {
                        match member {
                            ClassLikeMember::Method(method) => {
                                if is_constructor(method) {
                                    for parameter in method.parameter_list.parameters.iter() {
                                        let name = &parameter.variable.name[1..];
                                        let ty = self
                                            .properties(index)
                                            .find(|f| f.php_name == name)
                                            .map(|f| &f.ty);
                                        if ty.is_some_and(|ty| self.nullable_changing(ty)) {
                                            found.push(parameter.span());
                                        }
                                    }
                                } else if let Some(at) = self.method_index(index, method.name.value)
                                {
                                    let signature = &self.classes[index].methods[at].signature;
                                    self.nullable_in(
                                        &method.parameter_list,
                                        method.return_type_hint.as_ref(),
                                        signature,
                                        &mut found,
                                    );
                                }
                            }
                            ClassLikeMember::Property(Property::Plain(plain)) => {
                                for item in plain.items.iter() {
                                    let variable = item.variable();
                                    let name = &variable.name[1..];
                                    let ty = self
                                        .properties(index)
                                        .find(|f| f.php_name == name)
                                        .map(|f| &f.ty);
                                    if ty.is_some_and(|ty| self.nullable_changing(ty)) {
                                        found.push(variable.span());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // A method of an interface declares its types as a class method does
                // (P2R-141, P2R-370).
                Statement::Interface(declaration) => {
                    let key = self.name_key(&declaration.name, declaration.name.value);
                    let Some(info) = self.interfaces.iter().find(|i| i.key == key) else {
                        continue;
                    };
                    for member in declaration.members.iter() {
                        let ClassLikeMember::Method(method) = member else {
                            continue;
                        };
                        let name = method.name.value.to_ascii_lowercase();
                        if let Some(found_method) = info.methods.iter().find(|m| m.key == name) {
                            self.nullable_in(
                                &method.parameter_list,
                                method.return_type_hint.as_ref(),
                                &found_method.signature,
                                &mut found,
                            );
                        }
                    }
                }
                // An enum method follows the rules for functions (P2R-155).
                Statement::Enum(declaration) => {
                    let key = self.name_key(&declaration.name, declaration.name.value);
                    let Some(index) = self.classes.iter().position(|c| c.key == key) else {
                        continue;
                    };
                    for member in declaration.members.iter() {
                        let ClassLikeMember::Method(method) = member else {
                            continue;
                        };
                        if let Some(at) = self.method_index(index, method.name.value) {
                            let signature = &self.classes[index].methods[at].signature;
                            self.nullable_in(
                                &method.parameter_list,
                                method.return_type_hint.as_ref(),
                                signature,
                                &mut found,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        for span in found {
            self.refuse(&span, NULLABLE_CHANGING);
        }
    }

    /// Adds to `found` each parameter and the return type of `signature` that is nullable
    /// and holds a changing type.
    fn nullable_in(
        &self,
        parameters: &FunctionLikeParameterList<'_>,
        returns: Option<&FunctionLikeReturnTypeHint<'_>>,
        signature: &Signature,
        found: &mut Vec<Span>,
    ) {
        for (parameter, converted) in parameters.parameters.iter().zip(&signature.parameters) {
            if self.nullable_changing(&converted.ty) {
                found.push(parameter.span());
            }
        }
        if let (Some(hint), Some(ty)) = (returns, &signature.returns)
            && self.nullable_changing(ty)
        {
            found.push(hint.span());
        }
    }

    /// Finds the changing types: a class holding one is one too, so this repeats until no
    /// class is added. `new` then takes their values by value (P2R-141, P2R-144).
    fn mark_changing(&mut self) {
        let mut grew = true;
        while grew {
            grew = false;
            for index in 0..self.classes.len() {
                let changing = self.classes[index].writable
                    || self.properties(index).any(|f| self.is_changing(&f.ty));
                if changing && !self.classes[index].changing {
                    self.classes[index].changing = true;
                    grew = true;
                }
            }
        }
        for index in 0..self.classes.len() {
            for at in 0..self.classes[index].fields.len() {
                if self.is_changing(&self.classes[index].fields[at].ty) {
                    self.classes[index].fields[at].mode = Mode::Owned;
                }
            }
        }
    }

    /// True for a changing type: a changing class, or a list or `Option` of one (P2R-141).
    pub(super) fn is_changing(&self, ty: &RustType) -> bool {
        match ty {
            RustType::Class(name) => self
                .class_named(name)
                .is_some_and(|index| self.classes[index].changing),
            RustType::Vec(inner)
            | RustType::Option(inner)
            | RustType::Optional(inner)
            | RustType::Collection(inner) => self.is_changing(inner),
            RustType::Union(name) => self
                .type_names
                .union(name)
                .is_some_and(|members| members.iter().any(|member| self.is_changing(member))),
            _ => false,
        }
    }

    /// True for a nullable type that holds a changing type (`?list<Cell>`), also as a list
    /// element: none of the `Option` forms of P2R-101 to P2R-105 moves without a copy
    /// (P2R-141).
    pub(super) fn nullable_changing(&self, ty: &RustType) -> bool {
        match ty {
            RustType::Option(inner) => self.is_changing(inner),
            RustType::Vec(element) => self.nullable_changing(element),
            // A map clones its values, which such a class does not derive (P2R-240), and so
            // does a collection's `first()` (P2R-440).
            RustType::Map(_, value) | RustType::Collection(value) => {
                self.is_changing(value) || self.nullable_changing(value)
            }
            // A union enum holds its member inline, as an `Option` does (P2R-230).
            RustType::Union(_) => self.is_changing(ty),
            // `PhpOptional` holds its value inline and is cloned where it is stored
            // (P2R-360).
            RustType::Optional(inner) => {
                self.is_changing(inner.inner()) || self.nullable_changing(inner)
            }
            _ => false,
        }
    }

    /// The type of the property with the PHP name `php` of the class `rust_name`.
    pub(super) fn property_type(&self, rust_name: &str, php: &[u8]) -> Option<RustType> {
        let index = self.class_named(rust_name)?;
        self.properties(index)
            .find(|f| f.php_name == php)
            .map(|f| f.ty.clone())
    }

    /// Every property of the class at `index`, in struct order.
    pub(super) fn properties(&self, index: usize) -> impl Iterator<Item = &ParameterSignature> {
        let class = &self.classes[index];
        class
            .fields
            .iter()
            .chain(class.declared.iter().map(|(f, _)| f))
            .chain(&class.derived)
    }

    /// The class a class declaration registered, when its name converts.
    pub(super) fn class_index(&self, declaration: &Class<'_>) -> Option<usize> {
        let key = self.name_key(&declaration.name, declaration.name.value);
        self.classes.iter().position(|c| c.key == key)
    }

    /// True for an abstract class of the input with no members, parent, interfaces or
    /// traits, such as Laravel's base `Controller`: a class may extend it as if it had no
    /// parent (P2R-766).
    pub(super) fn empty_abstract(&self, key: &[u8]) -> bool {
        self.classes.iter().any(|class| class.key == key)
            && self.codebase.get_class_like(key).is_some_and(|class| {
                class.flags.is_abstract()
                    && class.methods.is_empty()
                    && class.properties.is_empty()
                    && class.constants.is_empty()
                    && class.direct_parent_class.is_none()
                    && class.direct_parent_interfaces.is_empty()
                    && class.used_traits.is_empty()
            })
    }

    pub(super) fn class_named(&self, rust_name: &str) -> Option<usize> {
        self.classes.iter().position(|c| c.rust_name == rust_name)
    }

    /// The method of the class at `index` with the PHP name `php`, in any letter case.
    pub(super) fn method_index(&self, index: usize, php: &[u8]) -> Option<usize> {
        let key = php.to_ascii_lowercase();
        self.classes[index]
            .methods
            .iter()
            .position(|m| m.key == key)
    }

    /// True when the class extends Spatie's `Data`, which the struct leaves out (P2R-350).
    /// Mago's parser accepts a list of parents, which PHP rejects. A `Data` the input
    /// declares itself is a class of the input, which converts with a Rust type.
    pub(super) fn extends_data(&self, declaration: &Class<'_>) -> bool {
        declaration.extends.as_ref().is_some_and(|extends| {
            extends.types.len() == 1
                && extends
                    .types
                    .iter()
                    .all(|parent| self.identifier_key(parent) == laravel_data::DATA)
        }) && self.laravel_data.included()
    }

    /// True when the attribute is one of laravel-data's, which only the methods of `Data`
    /// read, with arguments PHP accepts when it compiles the file (P2R-351, P2R-382).
    fn data_attribute(&self, attribute: &Attribute<'_>) -> bool {
        self.identifier_key(&attribute.name)
            .starts_with(b"spatie\\laraveldata\\attributes\\")
            && attribute.argument_list.as_ref().is_none_or(|list| {
                self.plain_arguments(
                    list.arguments.iter().map(|argument| match argument {
                        PartialArgument::Positional(positional) => {
                            Some(Argument::Positional(positional.clone()))
                        }
                        PartialArgument::Named(named) => Some(Argument::Named(named.clone())),
                        _ => None,
                    }),
                    true,
                )
            })
    }

    /// True when every argument is a string or int literal or `Name::class`, named ones
    /// last and each name once, or with `new_allowed`, `new C` of a class name with such
    /// arguments. `None` is a placeholder of a partial call. PHP compiles attribute
    /// arguments as constant expressions and rejects other forms, such as a call, when it
    /// compiles the file; Mago does not report them all (P2R-351, P2R-382).
    fn plain_arguments<'b>(
        &self,
        arguments: impl Iterator<Item = Option<Argument<'b>>>,
        new_allowed: bool,
    ) -> bool {
        let mut names: Vec<&[u8]> = Vec::new();
        for argument in arguments {
            let value = match argument {
                Some(Argument::Positional(positional)) => {
                    if !names.is_empty() || positional.ellipsis.is_some() {
                        return false;
                    }
                    positional.value
                }
                Some(Argument::Named(named)) => {
                    if names.contains(&named.name.value) {
                        return false;
                    }
                    names.push(named.name.value);
                    named.value
                }
                None => return false,
            };
            let plain = match value {
                // Mago gives no value for an escape PHP rejects, such as `\u{110000}`, and PHP
                // warns about an octal escape above \377 when it compiles the file (P2R-49).
                Expression::Literal(Literal::String(string)) => {
                    string.value.is_some() && !printer::octal_overflow(string.raw)
                }
                Expression::Literal(Literal::Integer(_)) => true,
                Expression::Access(Access::ClassConstant(access)) => {
                    matches!(access.class, Expression::Identifier(_))
                        && matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                            if constant.value.eq_ignore_ascii_case(b"class"))
                }
                // PHP runs it only when reflection reads the arguments (P2R-382).
                Expression::Instantiation(new) if new_allowed => {
                    matches!(new.class, Expression::Identifier(_))
                        && new.argument_list.as_ref().is_none_or(|list| {
                            self.plain_arguments(list.arguments.iter().cloned().map(Some), false)
                        })
                }
                _ => false,
            };
            if !plain {
                return false;
            }
        }
        true
    }

    /// True for a method named like a hook, in any letter case, of a class that is a `Data`
    /// class when `data`, that none of its `interfaces` declares, which is P2R-371's, and
    /// that neither `Data` nor a trait or interface of it has a real method of, which
    /// P2R-350 checks (P2R-380). It reads Mago's codebase, because the interfaces' own
    /// methods are read after the classes.
    fn hook_name(&self, data: bool, interfaces: &[usize], method: &Method<'_>) -> bool {
        data && named_like_hook(method)
            && !interfaces.iter().any(|&interface| {
                self.codebase
                    .method_exists(&self.interfaces[interface].key, method.name.value)
            })
            && !self.laravel_data.real_method(method.name.value)
    }

    /// Refuses everything a class of these slices may not hold (P2R-130, P2R-140).
    fn class_shape(&mut self, declaration: &Class<'_>) {
        let data = self.extends_data(declaration);
        let index = self.class_index(declaration);
        if let Some(index) = index {
            self.classes[index].data = data;
        }
        // The first group that holds an attribute this class may not leave out (P2R-381).
        if let Some(attributes) = declaration.attribute_lists.iter().find(|list| {
            !list
                .attributes
                .iter()
                .all(|attribute| self.data_attribute(attribute))
        }) {
            self.refuse(attributes, "attributes are not supported (P2R-07)");
        }
        let readonly = is_readonly(declaration);
        // An empty abstract class converts as an empty class, which nothing makes (P2R-766).
        let empty = declaration.members.is_empty()
            && declaration.extends.is_none()
            && declaration.implements.is_none();
        if let Some(modifier) = declaration.modifiers.iter().find(|m| {
            !matches!(m, Modifier::Readonly(_) | Modifier::Final(_))
                && !(empty && matches!(m, Modifier::Abstract(_)))
        }) {
            self.refuse(
                modifier,
                "only readonly and final may stand on a class (P2R-130)",
            );
        } else if let Some(modifier) = doubled_modifier(&declaration.modifiers) {
            self.refuse(modifier, DOUBLED_MODIFIER);
        }
        let empty_parent = declaration.extends.as_ref().is_some_and(|extends| {
            extends.types.len() == 1
                && extends
                    .types
                    .iter()
                    .all(|parent| self.empty_abstract(&self.identifier_key(parent)))
        });
        if let Some(extends) = &declaration.extends
            && !data
            && !empty_parent
        {
            self.refuse(
                extends,
                "a class that extends another is not supported (P2R-130)",
            );
        }
        // Each Data class stops at its own extends while the package is not 4.18's.
        if data && let Some(extends) = &declaration.extends {
            for problem in self.laravel_data.problems.clone() {
                self.refuse(extends, problem);
            }
        }
        if let Some(implements) = &declaration.implements {
            self.implements(declaration, implements);
        }
        let array_access = self
            .class_index(declaration)
            .is_some_and(|index| self.classes[index].array_access.is_some());
        let implemented = declaration
            .implements
            .as_ref()
            .map(|implements| self.implemented(implements))
            .unwrap_or_default();
        let mut constructors = 0;
        let mut hooks: Vec<Vec<u8>> = Vec::new();
        for member in declaration.members.iter() {
            let method = match member {
                ClassLikeMember::Method(method) => method,
                // Checked where the constants are read (P2R-280).
                ClassLikeMember::Constant(_) | ClassLikeMember::TraitUse(_) => continue,
                // A readonly class's properties are checked where they are read (P2R-840).
                ClassLikeMember::Property(_) => continue,
                _ if readonly => {
                    self.refuse(
                        member,
                        "a readonly class may hold only a constructor, methods and constants (P2R-130)",
                    );
                    continue;
                }
                _ => {
                    self.refuse(
                        member,
                        "a class may hold only a constructor, methods, properties and constants (P2R-140)",
                    );
                    continue;
                }
            };
            if index
                .is_some_and(|index| self.hook_name(data, &self.classes[index].interfaces, method))
            {
                let form = MemberForm::of_method(method, self.analysed(method).resolved);
                if !hook_form(method, &form) {
                    self.refuse(&method.name, DATA_HOOK);
                } else if hooks.contains(&lowercase(method)) {
                    // PHP rejects it when it compiles the file, and Mago does not report it.
                    self.refuse(
                        &method.name,
                        "PHP rejects a second method of this name in one class (P2R-380)",
                    );
                } else {
                    hooks.push(lowercase(method));
                    if !self.hook_shape(method, &form) {
                        self.left_out.push(method.span());
                    }
                }
                continue;
            }
            // A method of `ArrayAccess` or of an interface of the input may carry
            // `#[Override]` (P2R-221, P2R-852).
            let offset_method =
                array_access && ARRAY_ACCESS_METHODS.contains(&lowercase(method).as_slice());
            let overrides =
                offset_method || self.interface_method(&implemented, &lowercase(method));
            self.method_shape(method, overrides);
            // PHP checks an override against the parent, which Mago does not always do.
            if data && self.laravel_data.has_method(method.name.value) {
                self.refuse(&method.name, DATA_METHOD);
            }
            // PHP rejects a parameter that narrows the interface's mixed, and Mago does
            // not report it.
            if offset_method {
                let name = lowercase(method);
                for (at, parameter) in method.parameter_list.parameters.iter().enumerate() {
                    let interface = at == 0 || (at == 1 && name == b"offsetset");
                    if interface
                        && parameter
                            .hint
                            .as_ref()
                            .is_some_and(|hint| !matches!(hint, Hint::Mixed(_)))
                    {
                        self.refuse(
                            parameter,
                            "a parameter of an ArrayAccess method must keep the type mixed (P2R-220)",
                        );
                    }
                }
            }
            if is_constructor(method) {
                constructors += 1;
                if constructors > 1 {
                    self.refuse(
                        &method.name,
                        "a class can have one constructor only (P2R-130)",
                    );
                }
                // The body of a readonly class that declares properties sets them, which
                // `new` checks (P2R-840).
                let derived = readonly
                    && declaration
                        .members
                        .iter()
                        .any(|member| matches!(member, ClassLikeMember::Property(_)));
                self.constructor_shape(method, data, derived);
            }
        }
    }

    /// `implements ArrayAccess`, whose template arguments K and V the class records when
    /// both have Rust types; any other interface stops (P2R-130, P2R-220).
    fn implements(&mut self, declaration: &Class<'_>, implements: &Implements<'_>) {
        let keys: Vec<Vec<u8>> = implements
            .types
            .iter()
            .map(|identifier| self.identifier_key(identifier))
            .collect();
        match self.input_interfaces(&keys) {
            Some(Ok(interfaces)) => {
                // An interface that extends `ArrayAccess` brings its K and V (P2R-851).
                let array_access = interfaces.iter().any(|&i| self.interfaces[i].array_access);
                if let Some(index) = self.class_index(declaration) {
                    self.classes[index].interfaces = interfaces;
                    if array_access {
                        self.array_access_arguments(index, implements);
                    }
                }
                return;
            }
            Some(Err(message)) => {
                self.refuse(implements, message);
                return;
            }
            None => {}
        }
        if keys != [b"arrayaccess".to_vec()] {
            self.refuse(
                implements,
                "a class that implements an interface other than ArrayAccess alone is not supported (P2R-220)",
            );
            return;
        }
        if let Some(index) = self.class_index(declaration) {
            self.array_access_arguments(index, implements);
        }
    }

    /// The template arguments K and V of `ArrayAccess` that Mago gives the class `class`,
    /// from its own docblock or an interface's (P2R-220, P2R-851).
    pub(super) fn array_access_template(&self, class: &[u8]) -> Option<(TUnion, TUnion)> {
        let meta = self.codebase.get_class_like(class)?;
        let (_, found) = meta
            .template_extended_parameters
            .iter()
            .find(|(interface, _)| interface.as_bytes() == b"arrayaccess")?;
        let argument = |name: &[u8]| {
            found
                .iter()
                .find(|(parameter, _)| parameter.as_bytes() == name)
                .map(|(_, ty)| ty.clone())
        };
        Some((argument(b"K")?, argument(b"V")?))
    }

    /// Records the template arguments K and V of `ArrayAccess` that Mago gives the class at
    /// `index`, from its own docblock or an interface's, when both have Rust types other
    /// than float (P2R-220, P2R-851).
    fn array_access_arguments(&mut self, index: usize, implements: &Implements<'_>) {
        let class = self.classes[index].key.clone();
        let arguments = self.array_access_template(&class);
        // A `mixed` slot keeps an int where P2R-25 would make a float of it, so a float K
        // or V, or a union with a float member, has no faithful form (P2R-230).
        let rust = |union: &TUnion| {
            types::declared_type(union, &self.type_names)
                .ok()
                .filter(|ty| match ty.inner() {
                    RustType::F64 => false,
                    RustType::Union(name) => self
                        .type_names
                        .union(name)
                        .is_some_and(|members| !members.contains(&RustType::F64)),
                    _ => true,
                })
        };
        let typed = arguments.filter(|(key, value)| {
            !key.is_mixed() && !value.is_mixed() && rust(key).is_some() && rust(value).is_some()
        });
        match typed {
            Some(arguments) => self.classes[index].array_access = Some(arguments),
            None => self.refuse(
                implements,
                "ArrayAccess converts only with @implements ArrayAccess<K, V> whose K and V have Rust types other than float (P2R-220)",
            ),
        }
    }

    /// The type Mago declares for parameter `position` of `method`, or for its return when
    /// `position` is `None`, with a `mixed` of an `ArrayAccess` method of the class at
    /// `class` replaced by K or V (P2R-220).
    fn templated<'u>(
        &'u self,
        class: usize,
        method: &Method<'_>,
        position: Option<usize>,
        declared: Option<&'u TUnion>,
    ) -> Option<&'u TUnion> {
        let Some((key, value)) = &self.classes[class].array_access else {
            return declared;
        };
        if !declared.is_some_and(TUnion::is_mixed) {
            return declared;
        }
        let name = lowercase(method);
        match (name.as_slice(), position) {
            (b"offsetexists" | b"offsetget" | b"offsetset" | b"offsetunset", Some(0)) => Some(key),
            (b"offsetset", Some(1)) | (b"offsetget", None) => Some(value),
            _ => declared,
        }
    }

    /// Refuses a method form no class or enum of these slices may hold (P2R-130,
    /// P2R-135, P2R-152, P2R-155). `overrides` allows `#[Override]` on a method that
    /// implements a method of `ArrayAccess` (P2R-221).
    pub(super) fn method_shape(&mut self, method: &Method<'_>, overrides: bool) {
        let form = MemberForm::of_method(method, self.analysed(method).resolved);
        if let Some(group) = form.attribute_groups.first()
            && !(overrides && form.only_override())
        {
            self.refuse(group, "attributes are not supported (P2R-07)");
        }
        if let Some(modifier) = form.first(&[ModifierKind::Abstract]) {
            self.refuse(modifier, "an abstract method is not supported (P2R-135)");
        }
        if form.by_reference {
            self.refuse(
                &method.name,
                "a method that returns by reference is not supported (P2R-135)",
            );
        }
        // PHP rejects these when it compiles the file; Mago does not report them.
        if let Some(modifier) = form.doubled() {
            self.refuse(modifier, DOUBLED_MODIFIER);
        }
        if let Some(modifier) = form.first(&[
            ModifierKind::Readonly,
            ModifierKind::PublicSet,
            ModifierKind::ProtectedSet,
            ModifierKind::PrivateSet,
        ]) {
            self.refuse(
                modifier,
                "PHP rejects readonly and a set visibility on a method (P2R-135)",
            );
        }
        if is_constructor(method) {
            if let Some(hint) = &method.return_type_hint {
                self.refuse(hint, "PHP rejects a return type on a constructor (P2R-130)");
            }
            if let Some(modifier) = form.first(&[ModifierKind::Static]) {
                self.refuse(modifier, "PHP rejects a static constructor (P2R-130)");
            }
        }
        if !is_constructor(method) && form.name.starts_with(b"__") {
            self.refuse(
                &method.name,
                "a method whose name starts with __ is not supported (P2R-130)",
            );
        }
        // PHP prints a warning for it when it compiles the file; Mago reports nothing.
        if !is_constructor(method) && form.final_private() {
            self.refuse(
                &method.name,
                "a private method cannot be final, and PHP warns about it (P2R-135)",
            );
        }
        // PHP rejects a `static` parameter type; Mago's parser accepts it, alone as a
        // modifier and inside a union as a type.
        for form in ParameterList::of(&method.parameter_list).parameters {
            if form.static_type {
                self.refuse(
                    &form,
                    "static can only be a return type, which PHP requires (P2R-154)",
                );
            } else if !is_constructor(method)
                && form
                    .modifiers
                    .iter()
                    .any(|m| matches!(m.kind, ModifierKind::Abstract | ModifierKind::Final))
            {
                self.refuse(
                    &form,
                    "PHP rejects a modifier on the parameter of a method (P2R-135)",
                );
            }
        }
    }

    /// Refuses a hook whose signature leaves the forms below, or whose body holds what Mago
    /// reports under a code that a left-out hook drops; true when it refused something
    /// (P2R-130, P2R-135, P2R-154, P2R-168, P2R-380). The tool reads nothing else of a
    /// hook, so the signature is kept to forms PHP always compiles.
    fn hook_shape(&mut self, method: &Method<'_>, form: &MemberForm) -> bool {
        let mut refused = !self.defaults_last(&method.parameter_list);
        // PHP deprecates `&` on a `void` method when it compiles the file.
        if form.by_reference {
            self.refuse(
                &method.name,
                "a method that returns by reference is not supported (P2R-135)",
            );
            refused = true;
        }
        let list = ParameterList::of(&method.parameter_list);
        for (at, (parameter, written)) in method
            .parameter_list
            .parameters
            .iter()
            .zip(&list.parameters)
            .enumerate()
        {
            let nullable = matches!(parameter.hint, None | Some(Hint::Nullable(_)));
            let problem = if written.static_type {
                Some("static can only be a return type, which PHP requires (P2R-154)")
            } else if written.promoted {
                Some("only a constructor parameter can be promoted to a property (P2R-130)")
            } else if written.name == Name::This {
                Some("a parameter cannot be named $this, which PHP rejects (P2R-135)")
            } else if written.name == Name::Superglobal {
                Some("PHP rejects a parameter named like a superglobal (P2R-380)")
            } else if list.repeats(at) {
                Some("PHP rejects a second parameter of this name (P2R-380)")
            } else if written.ampersand.is_some()
                || written.ellipsis.is_some()
                || !written.attribute_groups.is_empty()
                || !parameter
                    .hint
                    .as_ref()
                    .is_none_or(|hint| hook_hint(hint, false))
                || !parameter
                    .default_value
                    .as_ref()
                    .is_none_or(|default| hook_default(default.value, nullable))
            {
                Some(HOOK_SIGNATURE)
            } else {
                None
            };
            if let Some(problem) = problem {
                self.refuse(parameter, problem);
                refused = true;
            }
        }
        if let Some(hint) = &method.return_type_hint
            && !hook_hint(&hint.hint, true)
        {
            self.refuse(hint, HOOK_SIGNATURE);
            refused = true;
        }
        // The walk visits the signature too, so it runs only when the checks above found
        // nothing there, and one problem prints one line.
        let mut unchecked = false;
        if !refused {
            Unchecked.walk_method(method, &mut unchecked);
        }
        if unchecked {
            self.refuse(
                &method.name,
                "a hook that declares a function, in which self names no class, a class, interface, trait, enum or anonymous class, or that writes self, parent or static after a backslash, a deprecated cast, ${...}, case ...; with a semicolon, backticks, a string escape PHP rejects or an octal escape above \\377, $http_response_header, declare, or a closure parameter with a null default on a type without null, a default before a required one or a superglobal's name, is not supported: PHP rejects, deprecates or warns about them when it compiles the file, and the tool reads nothing else of a hook (P2R-380)",
            );
            refused = true;
        }
        // The closed list runs last, so a form that both checks refuse keeps the line above.
        if !refused && let Some(span) = outside_hook_body(method) {
            self.refuse(&span, HOOK_BODY);
            refused = true;
        }
        refused
    }

    /// A constructor converts only when every parameter promotes to a typed property and
    /// its body is empty (P2R-130). laravel-data's attributes are left out on every class
    /// (P2R-381); `data` (the class extends Spatie's `Data`) adds the check of the names
    /// `Data` declares (P2R-350). With `derived`, the body sets the properties a readonly
    /// class declares, which `new` checks as it converts it (P2R-840).
    fn constructor_shape(&mut self, method: &Method<'_>, data: bool, derived: bool) {
        match &method.body {
            MethodBody::Concrete(block) if block.statements.is_empty() || derived => {}
            _ => self.refuse(
                &method.name,
                "a constructor with a body is not supported (P2R-130)",
            ),
        }
        self.defaults_last(&method.parameter_list);
        let list = ParameterList::of(&method.parameter_list);
        for (parameter, written) in method
            .parameter_list
            .parameters
            .iter()
            .zip(&list.parameters)
        {
            let problem = if !written.promoted {
                Some(
                    "a constructor parameter that is not promoted to a property is not supported (P2R-130)",
                )
            } else if !written.typed {
                Some("a promoted property needs a declared type, as PHP requires (P2R-130)")
            } else if written.hooks {
                Some(
                    "a property hook is not supported, and PHP rejects one on a readonly property (P2R-130)",
                )
            } else if written.ampersand.is_some() || written.ellipsis.is_some() {
                Some("a promoted property cannot be by reference or variadic (P2R-130)")
            } else if let Some((fault, _)) = written.modifier_fault() {
                Some(modifier_problem(fault))
            } else if written.name == Name::This {
                Some("a parameter cannot be named $this, which PHP rejects (P2R-135)")
            } else if written.name == Name::Superglobal {
                Some("PHP rejects a parameter named like a superglobal (P2R-31)")
            } else if !parameter
                .attribute_lists
                .iter()
                .flat_map(|list| list.attributes.iter())
                .all(|attribute| self.data_attribute(attribute))
            {
                Some("attributes are not supported (P2R-07)")
            } else if data && DATA_PROPERTIES.contains(&written.php_name.as_slice()) {
                Some(DATA_PROPERTY)
            } else {
                None
            };
            if let Some(problem) = problem {
                self.refuse(parameter, problem);
            }
        }
    }

    /// The properties of the class at `index`: its promoted constructor parameters, each
    /// with the type Mago gives the property, which a docblock may refine (P2R-130).
    fn fields(&mut self, declaration: &Class<'_>, index: usize) {
        let Some(constructor) = declaration.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if is_constructor(method) => Some(method),
            _ => None,
        }) else {
            return;
        };
        let mut fields: Vec<ParameterSignature> = Vec::new();
        let list = ParameterList::of(&constructor.parameter_list);
        for (parameter, form) in constructor
            .parameter_list
            .parameters
            .iter()
            .zip(&list.parameters)
        {
            if !form.promoted || !form.typed {
                continue;
            }
            if !is_readonly(declaration)
                && !form
                    .modifiers
                    .iter()
                    .any(|m| m.kind == ModifierKind::Readonly)
            {
                self.classes[index].writable = true;
            }
            let php_name = form.php_name.as_slice();
            let Some(rust_name) = self.rust_name(php_name, &form.variable) else {
                continue;
            };
            if helpers::is_helper(&rust_name) {
                self.refuse(&form.variable, helpers::HELPER_NAME);
                continue;
            }
            if fields.iter().any(|f| f.rust_name == rust_name) {
                self.refuse(
                    &form.variable,
                    format!("{rust_name} is already the Rust name of another property (P2R-131)"),
                );
                continue;
            }
            let codebase = self.codebase;
            let class = self.name_key(&declaration.name, declaration.name.value);
            let declared = codebase
                .get_property(&class, parameter.variable.name)
                .and_then(|p| p.type_metadata.as_ref())
                .map(|t| &t.type_union);
            let Some(ty) = self.declared_type(parameter, declared, parameter.hint.as_ref()) else {
                continue;
            };
            if types::nullable_object(&ty) {
                self.refuse(parameter, types::NULLABLE_OBJECT);
                continue;
            }
            // No input reaches this today: declared_type refuses each type that built()
            // rejects first.
            if !types::built(&ty) {
                self.refuse(
                    parameter,
                    "only int, float, bool, string, list, nullable, enum and object properties are built so far (P2R-20)",
                );
                continue;
            }
            // A `self::Case` default names this class (P2R-168).
            let outer = self.current_class.replace(index);
            let default = parameter
                .default_value
                .as_ref()
                .map(|default| self.parameter_default(parameter, default.value, &ty));
            self.current_class = outer;
            let default = match default {
                Some(None) => continue,
                Some(found) => found,
                None => None,
            };
            fields.push(ParameterSignature {
                php_name: php_name.to_vec(),
                rust_name,
                snake: std::str::from_utf8(php_name)
                    .unwrap_or_default()
                    .to_snake_case(),
                ty,
                mode: Mode::Shared,
                default,
            });
        }
        self.classes[index].complete = fields.len() == constructor.parameter_list.parameters.len();
        self.classes[index].fields = fields;
    }

    /// The properties a class that is not readonly declares in its body, each with a type
    /// and a literal default (P2R-140). Each one can change.
    fn declared_properties(&mut self, declaration: &Class<'_>, index: usize) {
        if is_readonly(declaration) {
            self.derived_properties(declaration, index);
            return;
        }
        for member in declaration.members.iter() {
            let ClassLikeMember::Property(property) = member else {
                continue;
            };
            let Property::Plain(plain) = property else {
                self.refuse(property, "a property hook is not supported (P2R-140)");
                continue;
            };
            let form = MemberForm::of_property(property, self.analysed(property).resolved);
            let problem = if let Some(var) = form.var {
                Some((var, "var is not supported (P2R-140)"))
            } else if let Some(group) = form.attribute_groups.first() {
                Some((group.span, "attributes are not supported (P2R-07)"))
            } else if let Some(modifier) = form.doubled() {
                Some((modifier.span, DOUBLED_MODIFIER))
            } else if let Some(modifier) = form.wider_set() {
                Some((modifier.span, WIDER_SET))
            } else if form.final_private() {
                Some((
                    plain.span(),
                    "PHP rejects a property that is both final and private (P2R-140)",
                ))
            } else {
                form.first(&[
                    ModifierKind::Static,
                    ModifierKind::Readonly,
                    ModifierKind::Abstract,
                ])
                    .map(|modifier| {
                        (
                            modifier.span,
                            "a static, readonly or abstract declared property is not supported; PHP rejects a default on a readonly one (P2R-140)",
                        )
                    })
            };
            if let Some((span, message)) = problem {
                self.refuse(&span, message);
                continue;
            }
            for item in plain.items.iter() {
                match item {
                    _ if self.classes[index].data
                        && DATA_PROPERTIES.contains(&&item.variable().name[1..]) =>
                    {
                        self.refuse(item, DATA_PROPERTY);
                    }
                    PropertyItem::Concrete(item) if plain.hint.is_some() => {
                        self.declared_property(declaration, index, item, plain.hint.as_ref());
                    }
                    _ => self.refuse(item, NEEDS_DEFAULT),
                }
            }
        }
    }

    /// The properties a readonly class declares in its body, each with a type and no
    /// default, which its constructor's body sets (P2R-840).
    fn derived_properties(&mut self, declaration: &Class<'_>, index: usize) {
        for member in declaration.members.iter() {
            let ClassLikeMember::Property(property) = member else {
                continue;
            };
            let Property::Plain(plain) = property else {
                self.refuse(property, "a property hook is not supported (P2R-840)");
                continue;
            };
            let form = MemberForm::of_property(property, self.analysed(property).resolved);
            let problem = if let Some(var) = form.var {
                Some((var, "var is not supported (P2R-140)"))
            } else if let Some(group) = form.attribute_groups.first() {
                Some((group.span, "attributes are not supported (P2R-07)"))
            } else if let Some(modifier) = form.doubled() {
                Some((modifier.span, DOUBLED_MODIFIER))
            } else if let Some(modifier) = form.wider_set() {
                Some((modifier.span, WIDER_SET))
            } else {
                form.first(&[ModifierKind::Static, ModifierKind::Abstract])
                    .map(|modifier| {
                        (
                            modifier.span,
                            "a static or abstract property is not supported (P2R-840)",
                        )
                    })
            };
            if let Some((span, message)) = problem {
                self.refuse(&span, message);
                continue;
            }
            for item in plain.items.iter() {
                match item {
                    PropertyItem::Abstract(item) if plain.hint.is_some() => {
                        self.derived_property(declaration, index, &item.variable, plain.hint.as_ref());
                    }
                    _ => self.refuse(
                        item,
                        "a property of a readonly class needs a type and no default, and the constructor sets it (P2R-840)",
                    ),
                }
            }
        }
    }

    /// One property of a readonly class that its constructor's body sets, added to the
    /// class at `index` when its type converts (P2R-840).
    fn derived_property(
        &mut self,
        declaration: &Class<'_>,
        index: usize,
        variable: &DirectVariable<'_>,
        hint: Option<&Hint<'_>>,
    ) {
        let php_name = &variable.name[1..];
        let Some(rust_name) = self.rust_name(php_name, variable) else {
            return;
        };
        if self.properties(index).any(|f| f.rust_name == rust_name) {
            self.refuse(
                variable,
                format!("{rust_name} is already the Rust name of another property (P2R-131)"),
            );
            return;
        }
        let class = self.name_key(&declaration.name, declaration.name.value);
        let declared = self
            .codebase
            .get_property(&class, variable.name)
            .and_then(|p| p.type_metadata.as_ref())
            .map(|t| &t.type_union);
        let Some(ty) = self.declared_type(variable, declared, hint) else {
            return;
        };
        if types::nullable_object(&ty) {
            self.refuse(variable, types::NULLABLE_OBJECT);
            return;
        }
        self.classes[index].derived.push(ParameterSignature {
            php_name: php_name.to_vec(),
            rust_name,
            snake: std::str::from_utf8(php_name)
                .unwrap_or_default()
                .to_snake_case(),
            ty,
            mode: Mode::Shared,
            default: None,
        });
    }

    /// One declared property with a type and a default, added to the class at `index`
    /// when it converts (P2R-140).
    fn declared_property(
        &mut self,
        declaration: &Class<'_>,
        index: usize,
        item: &PropertyConcreteItem<'_>,
        hint: Option<&Hint<'_>>,
    ) {
        let php_name = &item.variable.name[1..];
        let Some(rust_name) = self.rust_name(php_name, &item.variable) else {
            return;
        };
        if self.properties(index).any(|f| f.rust_name == rust_name) {
            self.refuse(
                &item.variable,
                format!("{rust_name} is already the Rust name of another property (P2R-131)"),
            );
            return;
        }
        let codebase = self.codebase;
        let class = self.name_key(&declaration.name, declaration.name.value);
        let declared = codebase
            .get_property(&class, item.variable.name)
            .and_then(|p| p.type_metadata.as_ref())
            .map(|t| &t.type_union);
        let Some(ty) = self.declared_type(&item.variable, declared, hint) else {
            return;
        };
        if types::nullable_object(&ty) {
            self.refuse(&item.variable, types::NULLABLE_OBJECT);
            return;
        }
        // No input reaches this today: declared_type refuses each type that built() rejects
        // first.
        if !types::built(&ty) {
            self.refuse(
                &item.variable,
                "only int, float, bool, string, list, nullable, enum and object properties are built so far (P2R-20)",
            );
            return;
        }
        let Some(default) = self.default_value(item.value, &ty) else {
            return;
        };
        let signature = ParameterSignature {
            php_name: php_name.to_vec(),
            rust_name,
            snake: std::str::from_utf8(php_name)
                .unwrap_or_default()
                .to_snake_case(),
            ty,
            mode: Mode::Shared,
            default: None,
        };
        self.classes[index].declared.push((signature, default));
        self.classes[index].writable = true;
    }

    /// The Rust text of a declared property's default: a literal of the property's type,
    /// `null`, `[]` or an enum case (P2R-140).
    fn default_value(&mut self, value: &Expression<'_>, ty: &RustType) -> Option<String> {
        let literal = match lists::unparenthesized(value) {
            Expression::Literal(_) => true,
            // A case, never a constant, which P2R-140 does not list.
            Expression::Access(Access::ClassConstant(access)) => {
                self.enum_case_of(access).is_some()
            }
            Expression::UnaryPrefix(unary) => {
                matches!(unary.operator, UnaryPrefixOperator::Negation(_))
                    && matches!(
                        lists::unparenthesized(unary.operand),
                        Expression::Literal(Literal::Integer(_) | Literal::Float(_))
                    )
            }
            // A map literal too (P2R-241).
            Expression::Array(array) => {
                array.elements.is_empty() || matches!(ty.inner(), RustType::Map(..))
            }
            _ => false,
        };
        if !literal {
            self.refuse(
                value,
                "a property default must be a literal of the property's type, null, [] or an enum case (P2R-140)",
            );
            return None;
        }
        let inner = ty.inner();
        let (expr, found) = match lists::unparenthesized(value) {
            Expression::Array(_) if matches!(inner, RustType::Vec(_)) => {
                (RExpr::List(Vec::new()), inner.clone())
            }
            Expression::Array(array) if let RustType::Map(key, map_value) = inner => {
                self.map_literal(array, key, map_value)?
            }
            Expression::Literal(Literal::Null(_)) if matches!(ty, RustType::Option(_)) => {
                (RExpr::None, ty.clone())
            }
            other => self.expression(other)?,
        };
        // An int literal fits a float property (P2R-25), and a member value a union one
        // (P2R-231); every other value must have the property's type, or its inner type
        // for a nullable one.
        if found != *ty
            && found != *inner
            && !(found == RustType::I64 && *inner == RustType::F64)
            && nulls::member_path(&found, ty).is_none()
        {
            self.refuse(
                value,
                "a property default must have the property's type (P2R-140)",
            );
            return None;
        }
        let expr = self.declared_value(value, expr, &found, ty)?;
        let expr = nulls::wrapped(self.owned(expr, &found), &found, ty);
        Some(printer::expr(&expr, false))
    }

    /// The signature of every method of the class at `index`, other than the constructor
    /// (P2R-131, P2R-135).
    /// The signatures of the methods of the class or enum `name` at `index`, from its
    /// `members` (P2R-131, P2R-135, P2R-152, P2R-155).
    pub(super) fn method_signatures(
        &mut self,
        name: &LocalIdentifier<'_>,
        members: &Sequence<'_, ClassLikeMember<'_>>,
        index: usize,
        taken: &HashSet<String>,
    ) {
        let class = self.name_key(name, name.value);
        let is_enum = self.classes[index].is_enum;
        let methods = self.method_infos(&class, members, Some(index), is_enum, taken);
        self.classes[index].methods = methods;
    }

    /// The signatures of the methods in `members` of the class-like whose key is `class`:
    /// a class or enum entry `owner`, or an interface for `None` (P2R-135, P2R-370).
    pub(super) fn method_infos(
        &mut self,
        class: &[u8],
        members: &Sequence<'_, ClassLikeMember<'_>>,
        owner: Option<usize>,
        is_enum: bool,
        taken: &HashSet<String>,
    ) -> Vec<MethodInfo> {
        let codebase = self.codebase;
        let mut methods: Vec<MethodInfo> = Vec::new();
        // A `self::Case` default names this class or enum (P2R-168).
        let outer = std::mem::replace(&mut self.current_class, owner);
        // An interface that extends `ArrayAccess` keeps its methods out of the trait
        // (P2R-851).
        let array_access = owner.is_none()
            && self
                .interfaces
                .iter()
                .any(|interface| interface.key == class && interface.array_access);
        for member in members.iter() {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            if array_access && ARRAY_ACCESS_METHODS.contains(&lowercase(method).as_slice()) {
                continue;
            }
            // Of a model, only a finder converts; model_shape stops the others (P2R-473).
            if owner.is_some_and(|class| self.classes[class].model)
                && !self
                    .models
                    .iter()
                    .any(|model| model.key == class && model.finders.contains(&lowercase(method)))
            {
                continue;
            }
            // A hook is left out, or class_shape refuses its form (P2R-380).
            if is_constructor(method)
                || method.name.value.starts_with(b"__")
                || owner.is_some_and(|class| {
                    let class = &self.classes[class];
                    self.hook_name(class.data, &class.interfaces, method)
                })
            {
                continue;
            }
            let Some(rust_name) = self.rust_name(method.name.value, &method.name) else {
                continue;
            };
            // `new` is the constructor's name, and an own `clone` would replace the copy
            // of P2R-132 at every `.clone()`.
            if matches!(rust_name.as_str(), "new" | "clone") {
                self.refuse(
                    &method.name,
                    format!("a method named {rust_name} is not supported, because Rust uses that name (P2R-131)"),
                );
                continue;
            }
            // The helpers of P2R-115 take these names, and PHP itself rejects `cases`,
            // `from` and `tryFrom` in any letter case on a backed enum (P2R-155).
            let helper = matches!(
                rust_name.as_str(),
                "name" | "value" | "from" | "try_from" | "cases"
            ) || [&b"cases"[..], b"from", b"tryfrom"]
                .contains(&method.name.value.to_ascii_lowercase().as_slice());
            if is_enum && helper {
                self.refuse(
                    &method.name,
                    "an enum method may not take the name of name, value, from, tryFrom or cases (P2R-155)",
                );
                continue;
            }
            // PHP method names ignore letter case, so PHP rejects the second one, and Mago
            // does not report it.
            let key = method.name.value.to_ascii_lowercase();
            if methods
                .iter()
                .any(|m| m.signature.rust_name == rust_name || m.key == key)
            {
                self.refuse(
                    &method.name,
                    format!("{rust_name} is already the name of another method (P2R-131)"),
                );
                continue;
            }
            // Each call converts as the `preg_replace` it wraps (P2R-570).
            if let Some(class) = owner
                && self.preg_wrapper(method)
            {
                self.classes[class].wrappers.push(key);
                continue;
            }
            let Some(metadata) = codebase.get_method(class, method.name.value) else {
                // No input reaches this today: Mago scans every method that gets this far.
                // It guards a method that a later Mago version does not scan.
                self.refuse(
                    &method.name,
                    "Mago has no signature for this method (P2R-23)",
                );
                continue;
            };
            let mut converted = self.defaults_last(&method.parameter_list);
            let mut parameters: Vec<ParameterSignature> = Vec::new();
            let mut templated = Vec::new();
            // The `Closure` of a site middleware's `handle()` is the rest of the pipeline
            // (P2R-733).
            self.next_parameter = self.site
                && self
                    .middleware
                    .iter()
                    .any(|listed| listed.as_bytes() == class)
                && method.name.value.eq_ignore_ascii_case(b"handle");
            for (parameter, meta) in method
                .parameter_list
                .parameters
                .iter()
                .zip(metadata.parameters.iter())
            {
                let form = ParameterForm::of(parameter);
                if form.promoted {
                    // Mago's parser reads a bare `static` type as a modifier, which
                    // method_shape refuses (P2R-154).
                    if !form.static_modifier() {
                        self.refuse(
                            &form,
                            "only a constructor parameter can be promoted to a property (P2R-130)",
                        );
                    }
                    converted = false;
                    continue;
                }
                if parameter
                    .hint
                    .as_ref()
                    .is_some_and(|hint| names(hint, is_parent))
                {
                    self.refuse(parameter, "the type parent is not supported (P2R-154)");
                    converted = false;
                    continue;
                }
                let declared = meta.get_type_metadata().map(|t| &t.type_union);
                let mixed = declared.is_some_and(TUnion::is_mixed);
                let declared = match owner {
                    Some(index) => self
                        .templated(index, method, Some(parameters.len()), declared)
                        .cloned(),
                    None => declared.cloned(),
                };
                // A static method's `mixed` takes the types its calls pass, and its
                // problem stands here, where a method that converts reads it (P2R-870).
                let slot = (class.to_vec(), key.clone(), parameters.len());
                let declared = match (declared, self.mixed_parameters.get(&slot)) {
                    (Some(union), Some(joined)) if union.is_mixed() => match joined.clone() {
                        Ok(joined) => Some(joined),
                        Err(problem) => {
                            self.refuse(parameter, problem);
                            Some(union)
                        }
                    },
                    (declared, _) => declared,
                };
                // K and V are never mixed, so a mixed type that is gone was replaced.
                if mixed && !declared.as_ref().is_some_and(TUnion::is_mixed) {
                    templated.push(parameters.len());
                }
                match self.parameter(parameter, declared.as_ref(), taken, &parameters) {
                    Some(signature) => parameters.push(signature),
                    None => converted = false,
                }
            }
            self.next_parameter = false;
            if let Some(hint) = &method.return_type_hint
                && names(&hint.hint, is_parent)
            {
                self.refuse(hint, "the type parent is not supported (P2R-154)");
                continue;
            }
            let declared = metadata
                .return_type_metadata
                .as_ref()
                .map(|t| &t.type_union);
            let declared = match owner {
                Some(index) => self.templated(index, method, None, declared).cloned(),
                None => declared.cloned(),
            };
            let returns = self.return_type(
                method.return_type_hint.as_ref(),
                &method.name,
                declared.as_ref(),
            );
            if let (Some(returns), true) = (returns, converted) {
                let form = MemberForm::of_method(method, self.analysed(method).resolved);
                let hidden = [ModifierKind::Private, ModifierKind::Protected];
                methods.push(MethodInfo {
                    key,
                    php_name: method.name.value.to_vec(),
                    public: form.first(&hidden).is_none(),
                    signature: Signature {
                        rust_name,
                        parameters,
                        returns,
                        throws: false,
                    },
                    self_mode: Mode::Shared,
                    is_static: method
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Static(_))),
                    templated,
                });
            }
        }
        self.current_class = outer;
        methods
    }

    /// The constants of the class or enum at `index`, from its `members`, which start with
    /// the members of the traits it uses (P2R-156, P2R-280).
    fn constants(&mut self, members: &[&ClassLikeMember<'_>], index: usize) {
        let outer = self.current_class.replace(index);
        let mut constants: Vec<ConstantInfo> = Vec::new();
        for &member in members {
            let ClassLikeMember::Constant(constant) = member else {
                continue;
            };
            if let Some(attributes) = constant.attribute_lists.first() {
                self.refuse(attributes, "attributes are not supported (P2R-07)");
                continue;
            }
            let mut items = constant.items.iter();
            let (Some(item), None) = (items.next(), items.next()) else {
                self.refuse(
                    constant,
                    "a const statement may declare one constant only (P2R-156)",
                );
                continue;
            };
            // PHP rejects both when it compiles the file; Mago reports neither.
            if item.name.value.eq_ignore_ascii_case(b"class") {
                self.refuse(&item.name, "PHP reserves the constant name class (P2R-156)");
                continue;
            }
            if bad_constant_modifiers(&constant.modifiers) {
                self.refuse(
                    constant,
                    "a constant takes one visibility and final at most, which PHP checks (P2R-156)",
                );
                continue;
            }
            if final_private(&constant.modifiers) {
                self.refuse(
                    constant,
                    "a private constant cannot be final, which PHP rejects (P2R-156)",
                );
                continue;
            }
            let php = String::from_utf8_lossy(item.name.value);
            let Some(rust_name) = names::constant_name(&php) else {
                self.refuse(
                    &item.name,
                    format!("the constant name {php} has no Rust form (P2R-156)"),
                );
                continue;
            };
            let class = &self.classes[index];
            // In Rust a case and a constant share the names of the type, and PHP rejects a
            // constant with the name of a case, which Mago does not report. A method name
            // always holds a lowercase letter, so it never takes a constant's name.
            let taken = self.has_case(&class.key, item.name.value)
                || constants.iter().any(|c| c.rust_name == rust_name)
                || (class.is_enum
                    && self
                        .case_paths(&class.rust_name)
                        .iter()
                        .any(|path| path.rsplit("::").next() == Some(rust_name.as_str())));
            if taken {
                self.refuse(
                    &item.name,
                    format!("the constant {rust_name} takes the name of a case or constant of this type (P2R-156)"),
                );
                continue;
            }
            if let Expression::Array(array) = item.value {
                let typed = constant
                    .hint
                    .as_ref()
                    .is_none_or(|hint| matches!(hint, Hint::Array(_)));
                // A first element without a key makes a list (P2R-820), with one a map.
                let list = matches!(array.elements.first(), Some(ArrayElement::Value(_)));
                if !typed {
                    self.refuse(
                        item.value,
                        if list {
                            "a string list constant converts only with the type array or none (P2R-820)"
                        } else {
                            "a string map constant converts only with the type array or none (P2R-281)"
                        },
                    );
                    continue;
                }
                if list {
                    let Some(values) = self.string_values(array) else {
                        continue;
                    };
                    let count = array.elements.len();
                    constants.push(ConstantInfo {
                        php_name: item.name.value.to_vec(),
                        line: format!("    pub const {rust_name}: [&str; {count}] = [{values}];"),
                        rust_name,
                        // Its reads stop outside a `foreach`, which gives `String` values
                        // (P2R-820).
                        ty: RustType::String,
                        known: None,
                        text: None,
                        pairs: false,
                        list: true,
                    });
                    continue;
                }
                let Some(pairs) = self.string_pairs(array) else {
                    continue;
                };
                constants.push(ConstantInfo {
                    php_name: item.name.value.to_vec(),
                    line: format!("    pub const {rust_name}: &[(&str, &str)] = &[{pairs}];"),
                    rust_name,
                    // Its reads stop outside `strtr`, so this type is never read (P2R-281).
                    ty: RustType::String,
                    known: None,
                    text: None,
                    pairs: true,
                    list: false,
                });
                continue;
            }
            let Some((value, value_type)) = self.constant_value(item.value) else {
                continue;
            };
            let ty = match &constant.hint {
                None => value_type.clone(),
                Some(hint) => match self.constant_type(hint) {
                    Some(ty) => ty,
                    None => {
                        self.refuse(
                            hint,
                            "a constant's type must be int, float, bool, string or an enum of this file (P2R-156)",
                        );
                        continue;
                    }
                },
            };
            // PHP stores an int as a float in a float constant, so `-0` is `0.0` (P2R-25).
            let value = match (&ty, &value_type, printer::literal_value(&value)) {
                (RustType::F64, RustType::I64, Some(int)) => RExpr::Float(int as f64),
                _ => value,
            };
            let line = format!(
                "    pub const {rust_name}: {} = {};",
                constant_rust_type(&ty),
                printer::expr(&value, false)
            );
            let known = match ty {
                RustType::I64 => printer::literal_value(&value),
                _ => None,
            };
            let text = match value {
                RExpr::Str(text) => Some(text),
                _ => None,
            };
            constants.push(ConstantInfo {
                php_name: item.name.value.to_vec(),
                rust_name,
                ty,
                line,
                known,
                text,
                pairs: false,
                list: false,
            });
        }
        let refused: Vec<Vec<u8>> = members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::Constant(constant) => Some(constant),
                _ => None,
            })
            .flat_map(|constant| constant.items.iter().map(|item| item.name.value.to_vec()))
            .filter(|name| !constants.iter().any(|c| c.php_name == *name))
            .collect();
        self.classes[index].refused_constants = refused;
        self.classes[index].constants = constants;
        self.current_class = outer;
    }

    /// The `pub const` lines of the class or enum at `index`, then a blank line, first in
    /// its `impl` block; nothing when it has none (P2R-157).
    pub(super) fn constant_lines(&self, index: usize) -> Vec<String> {
        let constants = &self.classes[index].constants;
        let mut lines: Vec<String> = constants.iter().map(|c| c.line.clone()).collect();
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// The value of a constant: an int or float literal, with or without unary minus, a
    /// bool or string literal, or a case of an enum of the file (P2R-156).
    fn constant_value(&mut self, value: &Expression<'_>) -> Option<(RExpr, RustType)> {
        let number = |e: &Expression<'_>| {
            matches!(
                e,
                Expression::Literal(Literal::Integer(_) | Literal::Float(_))
            )
        };
        match value {
            Expression::Literal(
                Literal::Integer(_)
                | Literal::Float(_)
                | Literal::String(_)
                | Literal::True(_)
                | Literal::False(_),
            ) => self.expression(value),
            Expression::UnaryPrefix(unary)
                if matches!(unary.operator, UnaryPrefixOperator::Negation(_))
                    && number(unary.operand) =>
            {
                self.expression(value)
            }
            // PHP rejects `static::` in a constant's value.
            Expression::Access(Access::ClassConstant(access))
                if self.enum_case_of(access).is_some()
                    && !matches!(access.class, Expression::Static(_)) =>
            {
                self.expression(value)
            }
            // String literals joined by `.`, which PHP folds into one string.
            Expression::Binary(binary)
                if matches!(binary.operator, BinaryOperator::StringConcat(_)) =>
            {
                let mut joined = String::new();
                for part in [binary.lhs, binary.rhs] {
                    let (text, ty) = self.constant_value(part)?;
                    // A number or bool joins as PHP's string of it, which this form leaves out.
                    let (RExpr::Str(text), RustType::String) = (text, ty) else {
                        self.refuse(
                            part,
                            "a constant's value joins only string literals with . (P2R-156)",
                        );
                        return None;
                    };
                    joined.push_str(&text);
                }
                Some((RExpr::Str(joined), RustType::String))
            }
            _ => {
                self.refuse(
                    value,
                    "a constant's value must be a literal or a case of an enum of this file (P2R-156)",
                );
                None
            }
        }
    }

    /// The pairs of a string map constant's array literal, as Rust text in the literal's
    /// order, or `None` with a problem recorded (P2R-281).
    fn string_pairs(&mut self, array: &Array<'_>) -> Option<String> {
        if array.elements.is_empty() {
            self.refuse(
                array,
                "a string map constant needs at least one pair (P2R-281)",
            );
            return None;
        }
        let mut pairs: Vec<(String, String)> = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                self.refuse(
                    element,
                    "a string map constant needs a string literal key on every element (P2R-281)",
                );
                return None;
            };
            let (
                Expression::Literal(Literal::String(key)),
                Expression::Literal(Literal::String(value)),
            ) = (pair.key, pair.value)
            else {
                self.refuse(
                    pair,
                    "a string map constant needs a string literal key and a string literal value on every element (P2R-281)",
                );
                return None;
            };
            let key = self.string_literal(key)?;
            let value = self.string_literal(value)?;
            // `strtr` ignores an empty key with a warning, which Rust does not print.
            if key.is_empty() {
                self.refuse(
                    pair,
                    "a string map constant cannot hold an empty key (P2R-281)",
                );
                return None;
            }
            if pairs.iter().any(|(seen, _)| *seen == key) {
                self.refuse(
                    pair,
                    "a key appears twice in this string map constant (P2R-281)",
                );
                return None;
            }
            pairs.push((key, value));
        }
        Some(
            pairs
                .into_iter()
                .map(|(key, value)| {
                    format!(
                        "({}, {})",
                        printer::expr(&RExpr::Str(key), false),
                        printer::expr(&RExpr::Str(value), false)
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    /// The values of a string list constant's array literal, as Rust text in the literal's
    /// order, or `None` with a problem recorded (P2R-820). The first element has no key.
    fn string_values(&mut self, array: &Array<'_>) -> Option<String> {
        let mut values = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::Value(value) = element else {
                self.refuse(
                    element,
                    "a string list constant needs a string literal without a key on every element (P2R-820)",
                );
                return None;
            };
            let Expression::Literal(Literal::String(literal)) = value.value else {
                self.refuse(
                    element,
                    "a string list constant needs a string literal without a key on every element (P2R-820)",
                );
                return None;
            };
            let text = self.string_literal(literal)?;
            values.push(printer::expr(&RExpr::Str(text), false));
        }
        Some(values.join(", "))
    }

    /// The Rust path of the string list constant that `access` reads, or `None` (P2R-820).
    pub(super) fn list_constant(&self, access: &ClassConstantAccess<'_>) -> Option<String> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return None;
        };
        let key = self.class_key(access.class)?;
        let class = self.classes.iter().find(|c| c.key == key)?;
        let constant = class.constants.iter().find(|c| c.php_name == name.value)?;
        constant
            .list
            .then(|| format!("{}::{}", class.rust_name, constant.rust_name))
    }

    /// The Rust path of the string map constant that `access` reads, or `None` (P2R-281).
    pub(super) fn pairs_constant(&self, access: &ClassConstantAccess<'_>) -> Option<String> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return None;
        };
        let key = self.class_key(access.class)?;
        let class = self.classes.iter().find(|c| c.key == key)?;
        let constant = class.constants.iter().find(|c| c.php_name == name.value)?;
        constant
            .pairs
            .then(|| format!("{}::{}", class.rust_name, constant.rust_name))
    }

    /// The Rust type of a constant's declared type (P2R-156).
    fn constant_type(&self, hint: &Hint<'_>) -> Option<RustType> {
        match hint {
            Hint::Integer(_) => Some(RustType::I64),
            Hint::Float(_) => Some(RustType::F64),
            Hint::Bool(_) => Some(RustType::Bool),
            Hint::String(_) => Some(RustType::String),
            Hint::Self_(_) | Hint::Static(_) => {
                let class = &self.classes[self.current_class?];
                class.is_enum.then(|| class.own_type())
            }
            Hint::Identifier(identifier) => {
                match self.type_names.get(&self.identifier_key(identifier)) {
                    Some(ty @ RustType::Enum(_)) => Some(ty.clone()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `C::NAME`, `self::NAME` and `static::NAME` for a constant of a class or enum of the
    /// file, with its declared type. An int constant is a known value, as a literal is
    /// (P2R-50, P2R-156).
    pub(super) fn constant_read(
        &self,
        access: &ClassConstantAccess<'_>,
    ) -> Option<(RExpr, RustType)> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return None;
        };
        let key = self.class_key(access.class)?;
        let class = self.classes.iter().find(|c| c.key == key)?;
        let constant = class.constants.iter().find(|c| c.php_name == name.value)?;
        let path = format!("{}::{}", class.rust_name, constant.rust_name);
        let read = match constant.known {
            Some(value) => RExpr::Known(path, value),
            None => RExpr::Path(path),
        };
        Some((read, constant.ty.clone()))
    }

    /// The value of the string constant that `access` reads, taken from its declaration,
    /// where Mago's literal type would follow a docblock `@var` (P2R-260).
    pub(super) fn constant_text(&self, access: &ClassConstantAccess<'_>) -> Option<String> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return None;
        };
        let key = self.class_key(access.class)?;
        let class = self.classes.iter().find(|c| c.key == key)?;
        let constant = class.constants.iter().find(|c| c.php_name == name.value)?;
        constant.text.clone()
    }

    /// The type of `Name` read through the class or enum at `class`: a case gives the enum,
    /// a constant its declared type (P2R-112, P2R-156).
    pub(super) fn member_type(&self, class: usize, php: &[u8]) -> Option<RustType> {
        let info = &self.classes[class];
        if info.is_enum && self.has_case(&info.key, php) {
            return Some(info.own_type());
        }
        info.constants
            .iter()
            .find(|c| c.php_name == php)
            .map(|c| c.ty.clone())
    }

    /// True when `access` reads a constant its class or enum declares and the tool refused
    /// (P2R-156).
    pub(super) fn refused_constant(&self, access: &ClassConstantAccess<'_>) -> bool {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return false;
        };
        self.class_key(access.class)
            .and_then(|key| self.classes.iter().find(|c| c.key == key))
            .is_some_and(|class| class.refused_constants.iter().any(|n| n == name.value))
    }

    /// Refuses a class that holds itself by value, through its properties or those of
    /// other classes, because the struct would have no size; and one that holds an enum
    /// without cases, because no value of the struct could exist (P2R-130).
    fn check_containment(&mut self, program: &Program<'_>, index: usize) {
        let mut seen = vec![false; self.classes.len()];
        let mut pending = vec![index];
        let mut problem = None;
        while let Some(at) = pending.pop() {
            // `?C`, a union enum and `PhpOptional` hold their objects inline too (P2R-204,
            // P2R-230, P2R-360).
            let held: Vec<RustType> = self
                .properties(at)
                .flat_map(|field| match field.ty.inner() {
                    RustType::Union(name) => self.type_names.union(name).unwrap_or_default(),
                    RustType::Class(_) => vec![field.ty.inner().clone()],
                    RustType::Optional(inner) => vec![inner.inner().clone()],
                    _ => vec![field.ty.clone()],
                })
                .collect();
            for ty in &held {
                match ty {
                    RustType::Class(name) => match self.class_named(name) {
                        Some(found) if found == index => {
                            problem = Some(
                                "this class holds itself, so the Rust struct would have no size (P2R-130)",
                            );
                        }
                        Some(found) if !seen[found] => {
                            seen[found] = true;
                            pending.push(found);
                        }
                        _ => {}
                    },
                    RustType::Enum(name) if self.case_paths(name).is_empty() => {
                        problem = Some(
                            "this class holds an enum without cases, so no object of it can exist (P2R-130)",
                        );
                    }
                    _ => {}
                }
            }
        }
        let Some(problem) = problem else {
            return;
        };
        let declaration = program
            .statements
            .iter()
            .find_map(|statement| match statement {
                Statement::Class(declaration) if self.class_index(declaration) == Some(index) => {
                    Some(declaration)
                }
                _ => None,
            });
        if let Some(declaration) = declaration {
            self.refuse(&declaration.name, problem);
        }
    }

    /// The Rust lines of the class at `index`: the struct and its `impl` block with `new`
    /// and the converted methods (P2R-130, P2R-135, P2R-137).
    pub(super) fn class_item(&mut self, declaration: &Class<'_>, index: usize) -> Vec<String> {
        let name = self.classes[index].rust_name.clone();
        let properties: Vec<ParameterSignature> = self.properties(index).cloned().collect();
        // A value of a changing type is never copied (P2R-141).
        let derive = if self.classes[index].changing {
            "#[derive(Debug)]"
        } else {
            "#[derive(Clone, Debug)]"
        };
        let mut lines = vec![derive.to_owned()];
        if properties.is_empty() {
            lines.push(format!("pub struct {name} {{}}"));
        } else {
            lines.push(format!("pub struct {name} {{"));
            for field in &properties {
                let line = format!("pub {}: {},", field.rust_name, field.ty.owned());
                lines.push(emit(1, line));
            }
            lines.push("}".to_owned());
        }
        lines.push(String::new());
        lines.push(format!("impl {name} {{"));
        lines.extend(self.constant_lines(index));
        if self.classes[index].derived.is_empty() {
            lines.extend(self.plain_new(index));
        } else {
            lines.extend(self.derived_new(declaration, index));
        }
        // A method an interface declares goes into that interface's trait (P2R-371).
        self.check_missing(&declaration.name, &declaration.members, index);
        // The getters of the interfaces' properties come first (P2R-850).
        let mut traits = self.property_getters(&declaration.name, index);
        for member in declaration.members.iter() {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            let Some(at) = self.method_index(index, method.name.value) else {
                continue;
            };
            let slot = self.trait_slot(index, at);
            if let Some(interface) = self.trait_of(index, at) {
                self.check_trait_method(method, index, at, interface);
            }
            if let Some(method_lines) = self.method(method, index, at) {
                match slot {
                    Some(slot) => traits[slot].push(method_lines),
                    None => {
                        lines.push(String::new());
                        lines.extend(method_lines);
                    }
                }
            }
        }
        lines.push("}".to_owned());
        lines.extend(self.trait_impls(index, traits));
        lines
    }

    /// `new` of the class at `index`, which stores its parameters and the defaults of its
    /// declared properties (P2R-133, P2R-140).
    fn plain_new(&self, index: usize) -> Vec<String> {
        let name = &self.classes[index].rust_name;
        let fields = &self.classes[index].fields;
        let parameters: Vec<String> = fields
            .iter()
            .map(|f| format!("{}: {}", f.rust_name, f.mode.parameter(&f.ty)))
            .collect();
        let open = format!("pub fn new({}) -> {name} {{", parameters.join(", "));
        let stores: Vec<String> = fields
            .iter()
            .map(store)
            .chain(
                self.classes[index]
                    .declared
                    .iter()
                    .map(|(f, default)| format!("{}: {default}", f.rust_name)),
            )
            .collect();
        let literal = if stores.is_empty() {
            format!("{name} {{}}")
        } else {
            format!("{name} {{ {} }}", stores.join(", "))
        };
        vec![emit(1, open), emit(2, literal), "    }".to_owned()]
    }

    /// `new` of a readonly class whose constructor's body sets the properties the class
    /// declares: a `let` per value in body order, then the struct (P2R-840).
    fn derived_new(&mut self, declaration: &Class<'_>, index: usize) -> Vec<String> {
        let name = self.classes[index].rust_name.clone();
        let fields = self.classes[index].fields.clone();
        let derived = self.classes[index].derived.clone();
        let constructor = declaration.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if is_constructor(method) => Some(method),
            _ => None,
        });
        let statements: Vec<&Statement<'_>> = match constructor.map(|c| &c.body) {
            Some(MethodBody::Concrete(block)) => block.statements.iter().collect(),
            _ => Vec::new(),
        };
        let mut sets: Vec<(usize, &Expression<'_>)> = Vec::new();
        for statement in &statements {
            let found = derived_assignment(statement).and_then(|(php, value)| {
                Some((derived.iter().position(|f| f.php_name == php)?, value))
            });
            match found {
                Some((at, _)) if sets.iter().any(|(set, _)| *set == at) => self.refuse(
                    *statement,
                    "the constructor sets this property twice (P2R-840)",
                ),
                Some((_, value)) if reads_this(value) => self.refuse(
                    value,
                    "a value that sets a property may not read $this, because Rust has no struct yet (P2R-840)",
                ),
                Some(set) => sets.push(set),
                None => self.refuse(
                    *statement,
                    "the constructor's body may only set the properties the class declares in its body (P2R-840)",
                ),
            }
        }
        for (at, field) in derived.iter().enumerate() {
            if !sets.iter().any(|(set, _)| *set == at) {
                self.refuse(
                    &declaration.name,
                    format!(
                        "the constructor does not set the property ${}, which PHP rejects when it is read (P2R-840)",
                        String::from_utf8_lossy(&field.php_name)
                    ),
                );
            }
        }
        let signature = Signature {
            rust_name: "new".to_owned(),
            parameters: fields.clone(),
            returns: None,
            throws: false,
        };
        let of = BodyOf {
            name: constructor.map_or(&declaration.name, |c| &c.name),
            kind: "method",
            signature: &signature,
            parameters: &fields,
            templated: &[],
            depth: 2,
        };
        let span = constructor.map_or(declaration.span(), HasSpan::span);
        let outer_class = self.current_class.replace(index);
        let (body, parameters) = self.convert_body(&of, &[], |this, body| {
            for (at, value) in &sets {
                let field = &derived[*at];
                if let Some(value) = this.returned_value(value, &field.ty) {
                    let text = format!(
                        "let {} = {};",
                        field.rust_name,
                        printer::expr(&value, false)
                    );
                    body.push(emit(2, text));
                }
            }
            // The struct reads every parameter, after the values.
            for var in 0..fields.len() {
                this.variables.read(var, span);
            }
            let stores: Vec<String> = fields
                .iter()
                .map(store)
                .chain(derived.iter().map(|f| f.rust_name.clone()))
                .collect();
            body.push(emit(2, format!("{name} {{ {} }}", stores.join(", "))));
        });
        self.current_class = outer_class;
        let open = format!("pub fn new({}) -> {name} {{", parameters.join(", "));
        let mut lines = vec![emit(1, open)];
        lines.extend(body);
        lines.push("    }".to_owned());
        lines
    }

    /// The lines of a method, `pub fn name(&self, ...)` with its body, one level deep in
    /// the `impl` block (P2R-135).
    pub(super) fn method(
        &mut self,
        method: &Method<'_>,
        class: usize,
        at: usize,
    ) -> Option<Vec<String>> {
        let MethodBody::Concrete(block) = &method.body else {
            return None;
        };
        let signature = self.classes[class].methods[at].signature.clone();
        let mut parameters = Vec::new();
        // A static method has no `self` (P2R-152).
        if !self.classes[class].methods[at].is_static {
            parameters.push(ParameterSignature {
                php_name: THIS.to_vec(),
                rust_name: "self".to_owned(),
                snake: "self".to_owned(),
                ty: self.classes[class].own_type(),
                mode: self.classes[class].methods[at].self_mode,
                default: None,
            });
        }
        parameters.extend(signature.parameters.iter().cloned());
        // `self` is the first variable of a method that is not static.
        let first = parameters.len() - signature.parameters.len();
        let templated: Vec<usize> = self.classes[class].methods[at]
            .templated
            .iter()
            .map(|at| at + first)
            .collect();
        let outer_method = self.current_method.replace((class, at));
        let outer_class = self.current_class.replace(class);
        // A method has its own variables, as a function does.
        let statements: Vec<&Statement<'_>> = block.statements.iter().collect();
        // `return new R($model);` as the whole body (P2R-719).
        let outer_return = self.sole_return.take();
        if let [
            Statement::Return(Return {
                value: Some(Expression::Instantiation(new)),
                ..
            }),
        ] = statements.as_slice()
        {
            self.sole_return = Some(new.span());
        }
        let of = BodyOf {
            name: &method.name,
            kind: "method",
            signature: &signature,
            parameters: &parameters,
            templated: &templated,
            depth: 2,
        };
        let (body, parameters) = self.convert_body(&of, &statements, |_, _| {});
        self.current_method = outer_method;
        self.current_class = outer_class;
        self.sole_return = outer_return;
        // A method of a trait impl takes the trait's visibility (P2R-371).
        let public = if self.trait_of(class, at).is_some() {
            ""
        } else {
            "pub "
        };
        let open = format!(
            "{public}fn {}({}){} {{",
            signature.rust_name,
            parameters.join(", "),
            signature.returns_text()
        );
        if body.is_empty() {
            // rustfmt writes an empty body as `{}` on the same line.
            return Some(vec![emit(1, format!("{open}}}"))]);
        }
        let mut lines = vec![emit(1, open)];
        lines.extend(body);
        lines.push("    }".to_owned());
        Some(lines)
    }

    /// `new C(args)` and `new C` for a readonly class of the file (P2R-133).
    pub(super) fn instantiation(
        &mut self,
        instantiation: &Instantiation<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let key = self.class_key(instantiation.class);
        let index = key
            .as_ref()
            .and_then(|key| self.classes.iter().position(|c| c.key == *key));
        if self.app && index.is_none() && key.as_deref() == Some(b"illuminate\\http\\jsonresponse")
        {
            return self.json_response(instantiation, node);
        }
        if self.in_site_middleware()
            && index.is_none()
            && key.as_deref() == Some(b"symfony\\component\\httpfoundation\\redirectresponse")
        {
            return self.site_redirect(instantiation, node);
        }
        let Some(index) = index.filter(|&index| !self.classes[index].is_enum) else {
            let message = if matches!(instantiation.class, Expression::Parent(_)) {
                "parent is not supported (P2R-135)"
            } else {
                "new converts only for a class of this file (P2R-133)"
            };
            self.refuse_expression(node, message);
            return None;
        };
        if self.classes[index].model {
            self.refuse_expression(
                node,
                "new of a model is not supported, because this section creates no model (P2R-404)",
            );
            return None;
        }
        if self.classes[index].form.is_some() {
            self.refuse_expression(node, super::requests::FORM_USE);
            return None;
        }
        if self.classes[index].resource.is_some() {
            return self.resource_instantiation(instantiation, node, index);
        }
        // The refused constructor parameter is the problem reported for the class.
        if !self.classes[index].complete {
            self.record_refused(node);
            return None;
        }
        let name = self.classes[index].rust_name.clone();
        let parameters = self.classes[index].fields.clone();
        let arguments = match &instantiation.argument_list {
            Some(list) => self.arguments(list, &parameters, node)?,
            None if parameters.is_empty() => Vec::new(),
            None => {
                self.refuse(node, "a call must pass one argument per parameter (P2R-07)");
                return None;
            }
        };
        Some((
            RExpr::Call(format!("{name}::new"), arguments),
            RustType::Class(name),
        ))
    }

    /// `$o->p`: a property read with the type of the property's declaration, or `->name`
    /// and `->value` of an enum (P2R-113, P2R-134).
    pub(super) fn property(
        &mut self,
        access: &PropertyAccess<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        if let Some(converted) = self.attached_read(access, node) {
            return converted;
        }
        let (expr, ty) = self.property_target(access, node)?;
        // A model's date, held as the stored text, which Laravel reads as a Carbon where PHP
        // reads the property (P2R-405).
        let dated = self.carbon_read(node);
        if dated && matches!(ty.inner(), RustType::String) {
            self.helpers.insert((
                self.current_module,
                super::helpers::Helper::PhpDateCreateFromFormat,
            ));
            self.helpers
                .insert((self.current_module, super::helpers::Helper::PhpCarbon));
            return Some(match ty {
                RustType::Option(_) => (
                    RExpr::MethodCall(
                        Box::new(RExpr::MethodCall(Box::new(expr), "as_deref".into(), vec![])),
                        "map".into(),
                        vec![RExpr::Path("php_carbon".to_owned())],
                    ),
                    RustType::Option(Box::new(RustType::DateTime)),
                ),
                _ => (
                    RExpr::Call("php_carbon".to_owned(), vec![RExpr::Ref(Box::new(expr))]),
                    RustType::DateTime,
                ),
            });
        }
        // A property of a class whose properties nothing can change keeps the value a check
        // found, so where Mago types the read without null it is the value (P2R-748).
        if let RustType::Option(inner) = &ty
            && matches!(
                **inner,
                RustType::String | RustType::I64 | RustType::F64 | RustType::Bool
            )
            && self.unchanging_object(access)
            && self.expression_type(node).is_some_and(|union| {
                !union.has_nullish()
                    && types::rust_type(union, &self.type_names).is_ok_and(|found| found == **inner)
            })
        {
            let read = if **inner == RustType::String {
                RExpr::Method(Box::new(expr), "clone")
            } else {
                expr
            };
            let reason = "a property that cannot change keeps the value its check found";
            return Some((
                RExpr::MethodCall(
                    Box::new(read),
                    "expect".into(),
                    vec![RExpr::Str(reason.to_owned())],
                ),
                (**inner).clone(),
            ));
        }
        // Mago narrows a read after `instanceof Optional`, a null check or a write, and
        // PHP's type there is not the field's `PhpOptional` (P2R-360).
        if matches!(ty, RustType::Optional(_))
            && !self.expression_type(node).is_some_and(|union| {
                types::rust_type(union, &self.type_names).is_ok_and(|found| found == ty)
            })
        {
            self.refuse(node, super::optionals::OPTIONAL_USE);
            return None;
        }
        Some((expr, ty))
    }

    /// True when Mago types `node` as Laravel's `Carbon`, or `Carbon|null`: a model's date,
    /// which has no `false`. `Carbon|null` has no Rust type of its own, as
    /// `Option<PhpDateTime>` stands for `DateTime|false` (P2R-330), so the atoms decide
    /// (P2R-405).
    pub(super) fn carbon_read(&self, node: &impl HasSpan) -> bool {
        self.expression_type(node).is_some_and(|union| {
            let carbon = |atomic: &mago_codex::ttype::atomic::TAtomic| {
                matches!(atomic, mago_codex::ttype::atomic::TAtomic::Object(mago_codex::ttype::atomic::object::TObject::Named(named))
                    if named.name.as_bytes().eq_ignore_ascii_case(b"illuminate\\support\\carbon")
                        || named.name.as_bytes().eq_ignore_ascii_case(b"carbon\\carbon"))
            };
            union.types.iter().any(carbon)
                && union.types.iter().all(|atomic| {
                    carbon(atomic) || matches!(atomic, mago_codex::ttype::atomic::TAtomic::Null)
                })
        })
    }

    /// True when the object of `access` is of a class with no property that can change, a
    /// readonly class, and Mago's declared type of the property, its docblock included, may
    /// be null, so a read without null comes from a check (P2R-141, P2R-748).
    fn unchanging_object(&self, access: &PropertyAccess<'_>) -> bool {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return false;
        };
        let unchanging = |index: usize| {
            let mut property = b"$".to_vec();
            property.extend_from_slice(name.value);
            !self.classes[index].writable
                && self
                    .codebase
                    .get_property(&self.classes[index].key, &property)
                    .and_then(|found| found.type_metadata.as_ref())
                    .is_some_and(|declared| declared.type_union.has_nullish())
        };
        // Mago types `$this` as the class and `static`, so its class is the current one; a
        // variable, also the binding of a null check, has the type the converter gave it.
        if let Expression::Variable(Variable::Direct(variable)) =
            super::lists::unparenthesized(access.object)
        {
            if variable.name == b"$this" {
                return self.current_class.is_some_and(unchanging);
            }
            return match self.known_type(variable) {
                Some(RustType::Class(class)) => self.class_named(&class).is_some_and(unchanging),
                _ => false,
            };
        }
        let Some(union) = self.expression_type(access.object) else {
            return false;
        };
        match types::rust_type(union, &self.type_names) {
            Ok(RustType::Class(class)) => self.class_named(&class).is_some_and(unchanging),
            _ => false,
        }
    }

    /// `$o->p` as `property` gives it, also where it is the target of a write, which Mago's
    /// narrowed type of the read does not limit.
    pub(super) fn property_target(
        &mut self,
        access: &PropertyAccess<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let object = self.expression(access.object)?;
        if matches!(object.1.inner(), RustType::Union(_)) {
            self.refuse(node, UNION_MEMBER);
            return None;
        }
        if matches!(&object.1, RustType::Option(inner) if matches!(**inner, RustType::Class(_))) {
            self.refuse(
                node,
                "a property read on a value that may be null is not supported (P2R-106)",
            );
            return None;
        }
        let RustType::Class(class) = &object.1 else {
            return self.enum_property(access, node, object);
        };
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            self.refuse(node, "a property name must be a plain identifier (P2R-134)");
            return None;
        };
        // PHP property names keep their letter case.
        let field = self
            .class_named(class)
            .and_then(|index| self.properties(index).find(|f| f.php_name == name.value))
            .map(|f| (f.rust_name.clone(), f.ty.clone()));
        let Some((field, ty)) = field else {
            self.refuse(node, "this class has no property of that name (P2R-134)");
            return None;
        };
        Some((RExpr::Field(Box::new(object.0), field), ty))
    }

    /// `$o->m(args)`, with the method's return type, `None` for `void` (P2R-135).
    pub(super) fn method_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, Option<RustType>)> {
        if let Some(converted) = self.caught_call(call, node) {
            return converted;
        }
        // `Http::asForm()->..->post(..)` in a site (P2R-913).
        if let Some(converted) = self.http_call(call, node) {
            return converted;
        }
        // `config()->string(..)` in a site (P2R-916).
        if let Some(converted) = self.config_string(call, node) {
            return converted;
        }
        if let Some(converted) = self.current_url(call, node) {
            return converted;
        }
        if let Some(converted) = self.store_call(node) {
            return converted.map(|(call, ty)| (call, Some(ty)));
        }
        if let Some(converted) = self.request_call(call, node) {
            return converted;
        }
        if let Some(converted) = self.answer_call(call, node) {
            return converted;
        }
        if let Some(converted) = self.model_save(call, node) {
            return converted;
        }
        if let Some(converted) = self.resource_response(call, node) {
            return converted;
        }
        let Some((object, ty)) = self.expression(call.object) else {
            self.record_refused(node);
            return None;
        };
        if ty == RustType::DateTime {
            return self
                .date_method(call, node, object)
                .map(|(call, ty)| (call, Some(ty)));
        }
        if ty == RustType::HttpAnswer {
            return self.answer_method(call, node, object);
        }
        // A model's date: PHP throws on a call on null, as the `expect` panics, and Laravel
        // answers both with its 500 (P2R-405).
        if ty == RustType::Option(Box::new(RustType::DateTime)) && self.carbon_read(call.object) {
            self.waived.push((super::NULL_DATE_CALL, node.span()));
            let object = RExpr::MethodCall(
                Box::new(object),
                "expect".into(),
                vec![RExpr::Str(
                    "PHP throws on a call on a date the database holds as null".to_owned(),
                )],
            );
            return self
                .date_method(call, node, object)
                .map(|(call, ty)| (call, Some(ty)));
        }
        if let RustType::Collection(element) = &ty {
            return self
                .collection_method(call, node, object, element)
                .map(|(call, ty)| (call, Some(ty)));
        }
        if matches!(ty, RustType::Paginator(_) | RustType::PageLinks) {
            return self
                .paginator_method(call, node, object, &ty)
                .map(|(call, ty)| (call, Some(ty)));
        }
        // An enum value has the methods of its enum (P2R-155).
        let (RustType::Class(class) | RustType::Enum(class)) = &ty else {
            let message = if matches!(ty.inner(), RustType::Union(_)) {
                UNION_MEMBER
            } else if matches!(ty, RustType::Option(_)) {
                "a method call on a value that may be null is not supported (P2R-106)"
            } else {
                "a method call needs an object of a class of this file (P2R-135)"
            };
            self.refuse_expression(node, message);
            return None;
        };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            self.refuse_expression(node, "a method name must be a plain identifier (P2R-135)");
            return None;
        };
        if name.value.starts_with(b"__") {
            self.refuse_expression(
                node,
                "a method whose name starts with __ cannot be called (P2R-133)",
            );
            return None;
        }
        let found = self
            .class_named(class)
            .and_then(|index| Some((index, self.method_index(index, name.value)?)));
        let Some((index, at)) = found else {
            self.refuse_expression(node, "this class has no method of that name (P2R-135)");
            return None;
        };
        if self.classes[index].methods[at].is_static {
            self.refuse_expression(
                node,
                "a static method is called with ::, not through an object (P2R-153)",
            );
            return None;
        }
        let signature = self.classes[index].methods[at].signature.clone();
        let arguments = self.arguments(&call.argument_list, &signature.parameters, node)?;
        // A `&mut self` method changes the object its receiver chain starts from (P2R-144).
        if self.classes[index].methods[at].self_mode == Mode::Mut
            && !self.change_root(node, &object)
        {
            return None;
        }
        // rustc counts a call of the method through any object of its class (P2R-50).
        if self.current_method == Some((index, at)) {
            self.self_calls.push(call.span());
        }
        self.record_trait_use(index, at);
        let call = RExpr::MethodCall(Box::new(object), signature.rust_name, arguments);
        Some((
            self.raised(node, call, signature.throws)?,
            signature.returns,
        ))
    }

    /// `C::m(args)`, `self::m(args)` and `static::m(args)` for a static method of a class
    /// or enum of the file, with its return type, `None` for `void`; on an enum, also
    /// `from`, `tryFrom` and `cases` (P2R-114, P2R-153).
    pub(super) fn static_call(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, Option<RustType>)> {
        let problem = match call.class {
            Expression::Parent(_) => Some("parent:: is not supported (P2R-135)"),
            Expression::Self_(_) | Expression::Static(_) if self.current_class.is_none() => {
                Some("self:: and static:: work only inside a class or enum (P2R-153)")
            }
            _ => None,
        };
        if let Some(problem) = problem {
            self.refuse_expression(node, problem);
            return None;
        }
        // `Log::<level>(..)` in a site (P2R-910).
        if let Some(converted) = self.log_call(call, node) {
            return converted;
        }
        // `Http` outside the chain of P2R-913.
        if self.site && self.http_facade(call) {
            self.refuse_expression(node, super::client::HTTP);
            return None;
        }
        // `Mail` outside the statement that P2R-918 lowers.
        if self.site && self.mail_facade(call) {
            self.refuse_expression(node, super::mails::MAIL);
            return None;
        }
        if let Some(converted) = self.store_call(node) {
            return converted.map(|(call, ty)| (call, Some(ty)));
        }
        if self.names_date_time(call.class) {
            return self
                .date_create(call, node)
                .map(|(call, ty)| (call, Some(ty)));
        }
        let index = self
            .class_key(call.class)
            .and_then(|key| self.classes.iter().position(|c| c.key == key));
        if index.is_some_and(|index| self.classes[index].form.is_some()) {
            self.refuse_expression(node, super::requests::FORM_USE);
            return None;
        }
        if let Some(index) = index.filter(|&index| self.classes[index].resource.is_some()) {
            return self.resource_static(call, node, index);
        }
        let found = match (index, &call.method) {
            (Some(index), ClassLikeMemberSelector::Identifier(name)) => {
                Some((index, self.method_index(index, name.value)))
            }
            _ => None,
        };
        let (index, at) = match found {
            Some((index, Some(at))) => (index, at),
            // `from`, `tryFrom`, `cases`, and the problem of any other name (P2R-114).
            Some((index, None))
                if let ClassLikeMemberSelector::Identifier(name) = &call.method
                    && self.classes[index]
                        .wrappers
                        .contains(&name.value.to_ascii_lowercase()) =>
            {
                return self
                    .wrapper_call(call, node)
                    .map(|(call, ty)| (call, Some(ty)));
            }
            Some((index, None)) if self.classes[index].is_enum => {
                return self
                    .enum_call(call, node)
                    .map(|(call, ty)| (call, Some(ty)));
            }
            Some((_, None)) => {
                self.refuse_expression(node, "this class has no method of that name (P2R-153)");
                return None;
            }
            // A class or method given by a variable (`$b::m()`, `C::$m()`) reads it.
            None => {
                self.refuse_expression(
                    node,
                    "a static call needs a static method of a class or enum of this file (P2R-153)",
                );
                return None;
            }
        };
        if !self.classes[index].methods[at].is_static {
            self.refuse_expression(
                node,
                "a method that is not static cannot be called with :: (P2R-153)",
            );
            return None;
        }
        let signature = self.classes[index].methods[at].signature.clone();
        let arguments = self.arguments(&call.argument_list, &signature.parameters, node)?;
        // rustc counts a call of the method in its own body (P2R-50, P2R-152).
        if self.current_method == Some((index, at)) {
            self.self_calls.push(call.span());
        }
        let path = format!("{}::{}", self.classes[index].rust_name, signature.rust_name);
        let call = RExpr::Call(path, arguments);
        Some((
            self.raised(node, call, signature.throws)?,
            signature.returns,
        ))
    }
}

/// The problem of a property read or method call on a union value (P2R-232).
const UNION_MEMBER: &str =
    "a property read or method call on a value of a union type is not supported (P2R-232)";

/// The problem of a nullable or union type that holds a changing type (P2R-141, P2R-230).
pub(super) const NULLABLE_CHANGING: &str = "a nullable, union, map or collection type that holds objects whose class changes them is not supported (P2R-141, P2R-240, P2R-440)";

/// The problem of a declared property without a type or a default (P2R-140).
const NEEDS_DEFAULT: &str = "a declared property needs a type and a default value (P2R-140)";

/// The properties laravel-data 4.18 declares on `Data` (P2R-350).
const DATA_PROPERTIES: [&[u8]; 2] = [b"_additional", b"_dataContext"];

/// The methods PHP calls by itself that laravel-data 4.18's `Data` lacks (P2R-350).
pub(super) const IMPLICIT_METHODS: [&str; 8] = [
    "__construct",
    "__destruct",
    "__get",
    "__set",
    "__isset",
    "__unset",
    "__call",
    "__toString",
];

/// The problem of a property that `Data` already declares (P2R-350).
const DATA_PROPERTY: &str =
    "Spatie\\LaravelData\\Data already declares a property of this name (P2R-350)";

/// The problem of a method named like a method of `Data` (P2R-350).
const DATA_METHOD: &str = "Spatie\\LaravelData\\Data has a method of this name, and overriding it is not supported (P2R-350)";

/// The problem of a method named like a hook of laravel-data in another form (P2R-380).
const DATA_HOOK: &str = "laravel-data calls a method of this name as a public static method; another form, or an attribute on it, is not supported (P2R-380)";

/// The static methods that laravel-data calls on a `Data` class it builds from a request,
/// in lowercase (P2R-380).
const DATA_HOOKS: [&[u8]; 8] = [
    b"rules",
    b"messages",
    b"attributes",
    b"stoponfirstfailure",
    b"redirect",
    b"redirectroute",
    b"errorbag",
    b"authorize",
];

/// True for a method named like a hook of laravel-data, in any letter case (P2R-380).
fn named_like_hook(method: &Method<'_>) -> bool {
    DATA_HOOKS.contains(&lowercase(method).as_slice())
}

/// The problem of a modifier list PHP rejects when it compiles the file.
pub(super) const DOUBLED_MODIFIER: &str =
    "PHP rejects a modifier written twice and a second visibility (P2R-130)";

/// The first modifier of `modifiers` that repeats an earlier one, or that is a second
/// visibility (`public`, `protected`, `private`) or a second set visibility (`private(set)`),
/// which PHP rejects when it compiles the file and Mago does not report.
pub(super) fn doubled_modifier<'m, 'a>(
    modifiers: &'m Sequence<'a, Modifier<'a>>,
) -> Option<&'m Modifier<'a>> {
    members::doubled_at(modifiers.iter().map(members::kind)).and_then(|at| modifiers.iter().nth(at))
}

/// The problem of a set visibility wider than the visibility its property is read with.
pub(super) const WIDER_SET: &str =
    "PHP rejects a set visibility wider than the property's own visibility (P2R-130)";

/// The problem of a modifier PHP rejects on a constructor parameter, which the class and the
/// exception class constructors print alike (P2R-130).
pub(super) fn modifier_problem(fault: ModifierFault) -> &'static str {
    match fault {
        ModifierFault::Doubled => DOUBLED_MODIFIER,
        ModifierFault::StaticOrAbstract => {
            "PHP rejects static and abstract on a parameter (P2R-130)"
        }
        ModifierFault::WiderSet => WIDER_SET,
    }
}

/// The problem of a hook signature outside the forms that P2R-380 leaves out.
const HOOK_SIGNATURE: &str = "a hook's parameter or return type must be a class name, int, float, string, bool, array, iterable or object, with or without ?, or mixed (a return type also void, never, static or self), and a default must be a literal, true, false or null, with no variadic or by-reference parameter and no attribute on a parameter; the tool checks nothing else of a hook (P2R-380)";

/// True for a type a hook's signature may write: one name, with or without `?`, or `mixed`
/// alone, and for a return type also `void`, `never`, `static` or `self` alone. PHP compiles
/// each of these, where it rejects such forms as `?mixed`, `void $x` or `iterable|array`
/// and Mago does not report them (P2R-380).
fn hook_hint(hint: &Hint<'_>, returned: bool) -> bool {
    // PHP warns that it reads such a local name as a class name.
    let warned = |hint: &Hint<'_>| {
        matches!(hint, Hint::Identifier(Identifier::Local(name))
            if [&b"integer"[..], b"boolean", b"double", b"resource"]
                .iter()
                .any(|word| name.value.eq_ignore_ascii_case(word)))
    };
    let single = |hint: &Hint<'_>| {
        !warned(hint)
            && matches!(
                hint,
                Hint::Identifier(_)
                    | Hint::Integer(_)
                    | Hint::String(_)
                    | Hint::Bool(_)
                    | Hint::Float(_)
                    | Hint::Array(_)
                    | Hint::Iterable(_)
                    | Hint::Object(_)
            )
    };
    match hint {
        Hint::Nullable(nullable) => single(nullable.hint),
        Hint::Mixed(_) => true,
        Hint::Void(_) | Hint::Never(_) | Hint::Static(_) | Hint::Self_(_) => returned,
        other => single(other),
    }
}

/// True for a default a hook's parameter may have: a string, int or float literal, `true`
/// or `false`, and `null` only on a type with `?` or no type, since PHP deprecates an
/// implicit nullable type when it compiles the file (P2R-168, P2R-380).
fn hook_default(value: &Expression<'_>, nullable: bool) -> bool {
    match value {
        Expression::Literal(Literal::String(string)) => {
            string.value.is_some() && !printer::octal_overflow(string.raw)
        }
        Expression::Literal(
            Literal::Integer(_) | Literal::Float(_) | Literal::True(_) | Literal::False(_),
        ) => true,
        Expression::Literal(Literal::Null(_)) => nullable,
        _ => false,
    }
}

/// Finds in a hook what PHP rejects, deprecates or warns about when it compiles the file,
/// where Mago reports nothing or a code that a left-out hook drops: `self`, `parent` or
/// `static` after a backslash (`\self`), a function declared inside, in which `self` names
/// no class, a cast PHP removed or deprecates (`(real)`, `(integer)` and others), `${...}`,
/// `case 1;`, backticks, a string escape PHP rejects or an octal escape above `\377`,
/// `$http_response_header`, a class-like declared inside (an anonymous class too),
/// `declare`, and in a closure a `null` default on a type without null, a default before
/// a required parameter or a superglobal's name. PHP accepts such a
/// function itself, `Foo\self` and `${'x'}` outside a string, so this stops more than PHP
/// rejects (P2R-380).
struct Unchecked;

/// The Rust names of the classes whose properties an assignment writes, read from Mago's
/// types of the objects (P2R-718).
struct ModelWrites<'c, 'a> {
    converter: &'c Converter<'a>,
    found: Vec<String>,
}

impl ModelWrites<'_, '_> {
    fn walk(statement: &Statement<'_>, writes: &mut Self) {
        Finder.walk_statement(statement, writes);
    }
}

/// The walker of `ModelWrites`.
struct Finder;

impl<'ast, 'arena> Walker<'ast, 'arena, ModelWrites<'_, '_>> for Finder {
    fn walk_in_assignment(
        &self,
        assignment: &'ast Assignment<'arena>,
        writes: &mut ModelWrites<'_, '_>,
    ) {
        if let Expression::Access(Access::Property(access)) = lists::unparenthesized(assignment.lhs)
            && let Some(union) = writes.converter.expression_type(access.object)
            && let Ok(RustType::Class(name)) = types::rust_type(union, &writes.converter.type_names)
        {
            writes.found.push(name);
        }
    }
}

impl<'ast, 'arena> Walker<'ast, 'arena, bool> for Unchecked {
    fn walk_in_function(&self, _function: &'ast Function<'arena>, found: &mut bool) {
        *found = true;
    }

    // PHP deprecates a default before a parameter without one, as in a closure.
    fn walk_in_function_like_parameter_list(
        &self,
        list: &'ast FunctionLikeParameterList<'arena>,
        found: &mut bool,
    ) {
        *found |= ParameterList::of(list).early_default.is_some();
    }

    // PHP deprecates a `null` default on a type without null, such as `int $x = null`, and
    // rejects a parameter named like a superglobal.
    fn walk_in_function_like_parameter(
        &self,
        parameter: &'ast FunctionLikeParameter<'arena>,
        found: &mut bool,
    ) {
        let form = ParameterForm::of(parameter);
        *found |= form.name == Name::Superglobal;
        *found |= parameter
            .hint
            .as_ref()
            .is_some_and(|hint| !holds_null(hint))
            && form.default == DefaultValue::Null;
    }

    // PHP 8.0 removed `(real)` and `(unset)`; PHP 8.5 deprecates the other four.
    fn walk_in_unary_prefix(&self, unary: &'ast UnaryPrefix<'arena>, found: &mut bool) {
        *found |= matches!(
            unary.operator,
            UnaryPrefixOperator::IntegerCast(..)
                | UnaryPrefixOperator::BooleanCast(..)
                | UnaryPrefixOperator::DoubleCast(..)
                | UnaryPrefixOperator::BinaryCast(..)
                | UnaryPrefixOperator::RealCast(..)
                | UnaryPrefixOperator::UnsetCast(..)
        );
    }

    // PHP 8.5 deprecates this predefined variable when it compiles the file.
    fn walk_in_direct_variable(&self, variable: &'ast DirectVariable<'arena>, found: &mut bool) {
        *found |= variable.name == b"$http_response_header";
    }

    fn walk_in_indirect_variable(
        &self,
        _variable: &'ast IndirectVariable<'arena>,
        found: &mut bool,
    ) {
        *found = true;
    }

    fn walk_in_switch_case_separator(
        &self,
        separator: &'ast SwitchCaseSeparator,
        found: &mut bool,
    ) {
        *found |= matches!(separator, SwitchCaseSeparator::SemiColon(_));
    }

    fn walk_in_shell_execute_string(
        &self,
        _string: &'ast ShellExecuteString<'arena>,
        found: &mut bool,
    ) {
        *found = true;
    }

    // Mago gives no value for an escape PHP rejects, such as `\u{110000}`.
    fn walk_in_literal_string(&self, string: &'ast LiteralString<'arena>, found: &mut bool) {
        *found |= string.value.is_none() || printer::octal_overflow(string.raw);
    }

    fn walk_in_literal_string_part(&self, part: &'ast LiteralStringPart<'arena>, found: &mut bool) {
        *found |= part.value.is_none() || printer::octal_overflow(part.raw);
    }

    // A class-like declared inside, an anonymous class too, brings members the tool does
    // not check.
    fn walk_in_class(&self, _class: &'ast Class<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_interface(&self, _interface: &'ast Interface<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_trait(&self, _trait: &'ast Trait<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_enum(&self, _enum: &'ast Enum<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_anonymous_class(&self, _class: &'ast AnonymousClass<'arena>, found: &mut bool) {
        *found = true;
    }

    // PHP rejects `strict_types` there and warns about an unknown directive; `ticks` it
    // accepts, so this stops more than PHP rejects.
    fn walk_in_declare(&self, _declare: &'ast Declare<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_qualified_identifier(
        &self,
        identifier: &'ast QualifiedIdentifier<'arena>,
        found: &mut bool,
    ) {
        *found |= reserved_class_name(identifier.value);
    }

    fn walk_in_fully_qualified_identifier(
        &self,
        identifier: &'ast FullyQualifiedIdentifier<'arena>,
        found: &mut bool,
    ) {
        *found |= reserved_class_name(identifier.value);
    }
}

/// True for a written type that holds `null`: `?T`, `null`, `mixed`, or a union with one.
fn holds_null(hint: &Hint<'_>) -> bool {
    match hint {
        Hint::Nullable(_) | Hint::Null(_) | Hint::Mixed(_) => true,
        Hint::Union(union) => holds_null(union.left) || holds_null(union.right),
        Hint::Parenthesized(inner) => holds_null(inner.hint),
        _ => false,
    }
}

/// True for a name whose last part is `self`, `parent` or `static`, in any letter case.
fn reserved_class_name(name: &[u8]) -> bool {
    let last = name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name);
    [&b"self"[..], b"parent", b"static"]
        .iter()
        .any(|word| last.eq_ignore_ascii_case(word))
}

/// The problem of a hook body outside the closed list of P2R-510.
const HOOK_BODY: &str = "a hook's body is supported only as calls, if without else and foreach, with continue; inside a foreach, followed by one return of a value on a method that is not void or never; its expressions are literals, arrays, plain variables, reads of a property, an array key or a class constant, calls and new with positional arguments, !, &&, ||, ??, comparisons, . and double-quoted strings with plain variables inside, and closures (function or static function, typed parameters, : void, no use) whose bodies hold the same statements and return;, because PHP rejects some other forms when it compiles the file, Mago does not report them, and the tool reads nothing else of a hook (P2R-510)";

/// PHP's keywords and the type names it reserves, which PHP does not read as a function or
/// class name, where Mago reads `new match` and `list::m()` (P2R-510). `enum` is no
/// keyword there: Laravel names a rule class `Enum`.
const RESERVED_WORDS: [&[u8]; 81] = [
    b"__halt_compiler",
    b"abstract",
    b"and",
    b"array",
    b"as",
    b"break",
    b"callable",
    b"case",
    b"catch",
    b"class",
    b"clone",
    b"const",
    b"continue",
    b"declare",
    b"default",
    b"die",
    b"do",
    b"echo",
    b"else",
    b"elseif",
    b"empty",
    b"enddeclare",
    b"endfor",
    b"endforeach",
    b"endif",
    b"endswitch",
    b"endwhile",
    b"eval",
    b"exit",
    b"extends",
    b"final",
    b"finally",
    b"fn",
    b"for",
    b"foreach",
    b"function",
    b"global",
    b"goto",
    b"if",
    b"implements",
    b"include",
    b"include_once",
    b"instanceof",
    b"insteadof",
    b"interface",
    b"isset",
    b"list",
    b"match",
    b"namespace",
    b"new",
    b"or",
    b"print",
    b"private",
    b"protected",
    b"public",
    b"readonly",
    b"require",
    b"require_once",
    b"return",
    b"static",
    b"switch",
    b"throw",
    b"trait",
    b"try",
    b"unset",
    b"use",
    b"var",
    b"while",
    b"xor",
    b"yield",
    b"int",
    b"float",
    b"bool",
    b"string",
    b"true",
    b"false",
    b"null",
    b"void",
    b"iterable",
    b"object",
    b"mixed",
];

/// A function or class name that is not `self`, `parent`, `static` or a reserved word, in
/// any letter case, judged by its last part.
fn plain_name(name: &[u8]) -> bool {
    let last = name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name);
    !reserved_class_name(name)
        && !RESERVED_WORDS
            .iter()
            .any(|word| last.eq_ignore_ascii_case(word))
}

/// The first part of a hook body outside the closed list of P2R-510: statements of
/// `outside_statement`, then one `return` of a value. PHP compiles every form on the list
/// once its own checks hold, where the list of forms it rejects (`Unchecked`) never closed.
fn outside_hook_body(method: &Method<'_>) -> Option<Span> {
    // `hook_form` admits only a method with a body.
    let MethodBody::Concrete(block) = &method.body else {
        return Some(method.span());
    };
    let Some((last, before)) = block.statements.as_slice().split_last() else {
        return Some(block.span());
    };
    // PHP rejects a value returned from a void or never method.
    let returns_nothing = method
        .return_type_hint
        .as_ref()
        .is_some_and(|hint| matches!(hint.hint, Hint::Void(_) | Hint::Never(_)));
    before
        .iter()
        .find_map(|statement| outside_statement(statement, false, false))
        .or_else(|| match last {
            Statement::Return(Return {
                value: Some(value),
                terminator: Terminator::Semicolon(_),
                ..
            }) if !returns_nothing => outside_expression(value),
            other => Some(other.span()),
        })
}

/// The first part of `expression` outside the list of P2R-510.
fn outside_expression(expression: &Expression<'_>) -> Option<Span> {
    match expression {
        // `Unchecked` refuses an escape PHP rejects.
        Expression::Literal(_) => None,
        Expression::CompositeString(CompositeString::Interpolated(string))
            if string.prefix.is_none() =>
        {
            string.parts.iter().find_map(|part| match part {
                StringPart::Literal(_) => None,
                StringPart::Expression(inner) if plain_variable(inner) => None,
                StringPart::BracedExpression(braced) if plain_variable(braced.expression) => None,
                other => Some(other.span()),
            })
        }
        Expression::Array(array) => array.elements.iter().find_map(|element| match element {
            ArrayElement::KeyValue(entry) => {
                outside_expression(entry.key).or_else(|| outside_expression(entry.value))
            }
            ArrayElement::Value(entry) => outside_expression(entry.value),
            other => Some(other.span()),
        }),
        _ if plain_variable(expression) => None,
        // Reads only: PHP rejects `?->` and `[]` in a write when it compiles the file.
        Expression::Access(Access::Property(access)) => {
            outside_base(access.object).or_else(|| outside_selector(&access.property))
        }
        Expression::Access(Access::NullSafeProperty(access)) => {
            outside_base(access.object).or_else(|| outside_selector(&access.property))
        }
        Expression::Access(Access::ClassConstant(access)) => {
            outside_class(access.class).or_else(|| match &access.constant {
                ClassLikeConstantSelector::Identifier(_) => None,
                other => Some(other.span()),
            })
        }
        Expression::ArrayAccess(access) => {
            outside_base(access.array).or_else(|| outside_expression(access.index))
        }
        Expression::Call(Call::Function(call)) => {
            let callee = match call.function {
                Expression::Identifier(name) if plain_name(name.value()) => None,
                callee if plain_variable(callee) => None,
                other => Some(other.span()),
            };
            callee.or_else(|| outside_arguments(&call.argument_list))
        }
        Expression::Call(Call::Method(call)) => outside_base(call.object)
            .or_else(|| outside_selector(&call.method))
            .or_else(|| outside_arguments(&call.argument_list)),
        Expression::Call(Call::NullSafeMethod(call)) => outside_base(call.object)
            .or_else(|| outside_selector(&call.method))
            .or_else(|| outside_arguments(&call.argument_list)),
        // `self` and `static` name the hook's own class, which extends `Data`.
        Expression::Call(Call::StaticMethod(call)) => match call.class {
            Expression::Self_(_) | Expression::Static(_) => None,
            class => outside_class(class),
        }
        .or_else(|| outside_selector(&call.method))
        .or_else(|| outside_arguments(&call.argument_list)),
        Expression::Instantiation(new) => outside_class(new.class)
            .or_else(|| new.argument_list.as_ref().and_then(outside_arguments)),
        Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Not(_)) => {
            outside_expression(unary.operand)
        }
        // Not `instanceof`, which PHP rejects on a constant when it compiles the file.
        Expression::Binary(binary)
            if matches!(
                binary.operator,
                BinaryOperator::And(_)
                    | BinaryOperator::Or(_)
                    | BinaryOperator::NullCoalesce(_)
                    | BinaryOperator::Identical(_)
                    | BinaryOperator::NotIdentical(_)
                    | BinaryOperator::Equal(_)
                    | BinaryOperator::NotEqual(_)
                    | BinaryOperator::LessThan(_)
                    | BinaryOperator::LessThanOrEqual(_)
                    | BinaryOperator::GreaterThan(_)
                    | BinaryOperator::GreaterThanOrEqual(_)
                    | BinaryOperator::StringConcat(_)
            ) =>
        {
            outside_expression(binary.lhs).or_else(|| outside_expression(binary.rhs))
        }
        Expression::Closure(closure) => outside_closure(closure),
        other => Some(other.span()),
    }
}

/// The object of `->` or `?->`, or the base of `[..]`: a plain variable, a call, a read or
/// `new C(..)`, which PHP's grammar takes there. PHP fails to parse a closure or a number
/// there, where Mago reads them.
fn outside_base(base: &Expression<'_>) -> Option<Span> {
    let taken = plain_variable(base)
        || matches!(
            base,
            Expression::Call(_) | Expression::Access(_) | Expression::ArrayAccess(_)
        )
        || matches!(base, Expression::Instantiation(new) if new.argument_list.is_some());
    if taken {
        outside_expression(base)
    } else {
        Some(base.span())
    }
}

/// True for `$name` other than `$this`, which a static hook does not have.
fn plain_variable(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name != THIS)
}

/// A class written as a plain name.
fn outside_class(class: &Expression<'_>) -> Option<Span> {
    match class {
        Expression::Identifier(name) if plain_name(name.value()) => None,
        other => Some(other.span()),
    }
}

fn outside_selector(selector: &ClassLikeMemberSelector<'_>) -> Option<Span> {
    match selector {
        ClassLikeMemberSelector::Identifier(_) => None,
        other => Some(other.span()),
    }
}

/// Positional arguments without `...`: PHP rejects some orders of named and unpacked ones.
fn outside_arguments(list: &ArgumentList<'_>) -> Option<Span> {
    list.arguments.iter().find_map(|argument| match argument {
        Argument::Positional(positional) if positional.ellipsis.is_none() => {
            outside_expression(positional.value)
        }
        other => Some(other.span()),
    })
}

/// A closure with typed parameters, `: void`, no `use` and no attribute, whose body holds
/// only the statements of `outside_statement`.
fn outside_closure(closure: &Closure<'_>) -> Option<Span> {
    let void = closure
        .return_type_hint
        .as_ref()
        .is_some_and(|hint| matches!(hint.hint, Hint::Void(_)));
    if !void
        || !closure.attribute_lists.is_empty()
        || closure.ampersand.is_some()
        || closure.use_clause.is_some()
    {
        return Some(closure.span());
    }
    // The form comes from the parameter module (ADR 0008); the type is this list's own rule.
    let list = ParameterList::of(&closure.parameter_list);
    let written = closure.parameter_list.parameters.iter();
    for (at, (parameter, form)) in written.zip(&list.parameters).enumerate() {
        let typed = parameter
            .hint
            .as_ref()
            .is_some_and(|hint| hook_hint(hint, false) || matches!(hint, Hint::Callable(_)));
        // PHP rejects `$this`, a superglobal's name and a second parameter of one name.
        if !typed
            || !form.attribute_groups.is_empty()
            || !form.modifiers.is_empty()
            || form.ampersand.is_some()
            || form.ellipsis.is_some()
            || form.default != DefaultValue::None
            || form.hooks
            || form.name != Name::Plain
            || list.repeats(at)
        {
            return Some(form.span);
        }
    }
    closure
        .body
        .statements
        .iter()
        .find_map(|statement| outside_statement(statement, false, true))
}

/// A statement on the list: a call, `if` without `else` and `foreach`, each with braces,
/// `continue;` inside a `foreach` of the same function, since PHP rejects it outside a
/// loop, and `return;` in a void closure, since PHP rejects it where a value is due.
fn outside_statement(statement: &Statement<'_>, in_loop: bool, void: bool) -> Option<Span> {
    match statement {
        Statement::Return(Return {
            value: None,
            terminator: Terminator::Semicolon(_),
            ..
        }) if void => None,
        Statement::Expression(ExpressionStatement {
            expression,
            terminator: Terminator::Semicolon(_),
        }) if matches!(expression, Expression::Call(_)) => outside_expression(expression),
        Statement::If(If {
            condition,
            body: IfBody::Statement(body),
            ..
        }) if body.else_if_clauses.is_empty() && body.else_clause.is_none() => {
            outside_expression(condition).or_else(|| outside_block(body.statement, in_loop, void))
        }
        Statement::Foreach(foreach) => {
            let targets = match &foreach.target {
                ForeachTarget::Value(target) => vec![target.value],
                ForeachTarget::KeyValue(target) => vec![target.key, target.value],
            };
            // PHP rejects writing to `$this` or to `$GLOBALS` as a whole.
            let target = targets.into_iter().find_map(|target| match target {
                Expression::Variable(Variable::Direct(variable))
                    if variable.name != THIS && !SUPERGLOBALS.contains(&variable.name) =>
                {
                    None
                }
                other => Some(other.span()),
            });
            outside_expression(foreach.expression)
                .or(target)
                .or_else(|| match &foreach.body {
                    ForeachBody::Statement(body) => outside_block(body, true, void),
                    other => Some(other.span()),
                })
        }
        Statement::Continue(Continue {
            level: None,
            terminator: Terminator::Semicolon(_),
            ..
        }) if in_loop => None,
        other => Some(other.span()),
    }
}

/// A `{ .. }` block whose statements are all on the list.
fn outside_block(statement: &Statement<'_>, in_loop: bool, void: bool) -> Option<Span> {
    match statement {
        Statement::Block(block) => block
            .statements
            .iter()
            .find_map(|inner| outside_statement(inner, in_loop, void)),
        other => Some(other.span()),
    }
}

/// True for a public static method with a body and no attribute, the only form of a hook
/// that is left out (P2R-380). PHP checks an attribute such as `#[\Override]` when it loads
/// the class, and rejects a modifier other than `public`, `static` and `final`, or one
/// written twice, when it compiles the file.
fn hook_form(method: &Method<'_>, form: &MemberForm) -> bool {
    let count = |kind: ModifierKind| form.modifiers.iter().filter(|m| m.kind == kind).count();
    let statics = count(ModifierKind::Static);
    let publics = count(ModifierKind::Public);
    let finals = count(ModifierKind::Final);
    matches!(method.body, MethodBody::Concrete(_))
        && form.attribute_groups.is_empty()
        && statics == 1
        && publics <= 1
        && finals <= 1
        && statics + publics + finals == form.modifiers.len()
}

/// True for a class declared `readonly` (P2R-130).
fn is_readonly(declaration: &Class<'_>) -> bool {
    declaration
        .modifiers
        .iter()
        .any(|m| matches!(m, Modifier::Readonly(_)))
}

/// True for `__construct`, in any letter case.
fn is_constructor(method: &Method<'_>) -> bool {
    method.name.value.eq_ignore_ascii_case(b"__construct")
}

/// The methods of `ArrayAccess`, lowercase (P2R-220).
pub(super) const ARRAY_ACCESS_METHODS: [&[u8]; 4] =
    [b"offsetexists", b"offsetget", b"offsetset", b"offsetunset"];

/// The lowercase name of `method`: PHP method names ignore letter case.
fn lowercase(method: &Method<'_>) -> Vec<u8> {
    method.name.value.to_ascii_lowercase()
}

/// The Rust type of a constant: a string constant is a `&'static str` (P2R-156).
fn constant_rust_type(ty: &RustType) -> String {
    match ty {
        RustType::String => "&str".to_owned(),
        other => other.owned(),
    }
}

/// True when `hint`, or a hint inside `?` or a union, is one `found` accepts.
pub(super) fn names(hint: &Hint<'_>, found: fn(&Hint<'_>) -> bool) -> bool {
    match hint {
        Hint::Nullable(nullable) => names(nullable.hint, found),
        Hint::Parenthesized(inner) => names(inner.hint, found),
        Hint::Union(union) => names(union.left, found) || names(union.right, found),
        other => found(other),
    }
}

fn is_parent(hint: &Hint<'_>) -> bool {
    matches!(hint, Hint::Parent(_))
}

/// `self` or `static`, which name the class whose body holds them (P2R-154).
pub(super) fn is_own_class(hint: &Hint<'_>) -> bool {
    matches!(hint, Hint::Self_(_) | Hint::Static(_))
}

/// True for `final` and `private` together (P2R-130, P2R-156).
fn final_private(modifiers: &Sequence<'_, Modifier<'_>>) -> bool {
    members::final_private(modifiers.iter().map(members::kind))
}

/// True for constant modifiers PHP rejects when it compiles the file, and Mago does not
/// report: anything but one visibility and one `final` (P2R-156).
fn bad_constant_modifiers(modifiers: &Sequence<'_, Modifier<'_>>) -> bool {
    let count = |test: fn(&Modifier<'_>) -> bool| modifiers.iter().filter(|m| test(m)).count();
    let visibility = count(|m| {
        matches!(
            m,
            Modifier::Public(_) | Modifier::Protected(_) | Modifier::Private(_)
        )
    });
    let finals = count(|m| matches!(m, Modifier::Final(_)));
    visibility > 1 || finals > 1 || visibility + finals < modifiers.len()
}

/// How `new` stores a parameter in its field: a Copy value or a value it takes by value as
/// it is, with the shorthand, and any other value as an owned copy (P2R-133, P2R-137,
/// P2R-144).
/// The PHP name and the value of `$this->p = value;` (P2R-840).
fn derived_assignment<'a>(statement: &'a Statement<'a>) -> Option<(&'a [u8], &'a Expression<'a>)> {
    let Statement::Expression(statement) = statement else {
        return None;
    };
    let Expression::Assignment(assignment) = lists::unparenthesized(statement.expression) else {
        return None;
    };
    let Expression::Access(Access::Property(access)) = assignment.lhs else {
        return None;
    };
    let (
        AssignmentOperator::Assign(_),
        Expression::Variable(Variable::Direct(object)),
        ClassLikeMemberSelector::Identifier(property),
    ) = (&assignment.operator, access.object, &access.property)
    else {
        return None;
    };
    (object.name.get(1..) == Some(THIS)).then_some((property.value, assignment.rhs))
}

/// True when `value` reads `$this` (P2R-840).
fn reads_this(value: &Expression<'_>) -> bool {
    let mut found = Vec::new();
    super::nullsafe::Variables.walk_expression(value, &mut found);
    found.iter().any(|name| name.get(1..) == Some(THIS))
}

fn store(field: &ParameterSignature) -> String {
    let name = &field.rust_name;
    match &field.ty {
        ty if ty.is_copy() || field.mode == Mode::Owned => name.clone(),
        RustType::String => format!("{name}: {name}.to_string()"),
        RustType::Vec(_) | RustType::Collection(_) => format!("{name}: {name}.to_vec()"),
        RustType::Option(_) => format!("{name}: {name}.map(ToOwned::to_owned)"),
        _ => format!("{name}: {name}.clone()"),
    }
}
