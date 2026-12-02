//! Eloquent models: the columns of each table that the migrations declare, a struct per
//! model, and the column types told to Mago (P2R-400 to P2R-404).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::metadata::ttype::TypeMetadata;
use mago_codex::misc::VariableIdentifier;
use mago_codex::scanner::scan_program;
use mago_codex::ttype;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::union::TUnion;
use mago_codex::visibility::Visibility;
use mago_database::file::{File, FileId, FileType};
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_php_version::PHPVersion;
use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file;
use mago_syntax::walker::Walker;

use super::lists::unparenthesized;
use super::members::{MemberForm, ModifierKind};
use super::parameters::{DefaultValue, ParameterForm};
use super::{Converter, Mode, ParameterSignature, classes, expressions, filters, nulls, throws};
use crate::names;
use crate::printer::{self, BinOp, RExpr};
use crate::types::{self, COLLECTIONS, RustType};

impl Converter<'_> {
    /// The properties of the model `key`: its fields, or none when it has no struct; `None`
    /// for a class that is no model (P2R-401).
    pub(super) fn model_fields(&self, key: &[u8]) -> Option<Vec<ParameterSignature>> {
        let model = self.models.iter().find(|model| model.key == key)?;
        Some(match &model.fields {
            Ok(fields) => fields.iter().map(field_signature).collect(),
            Err(_) => Vec::new(),
        })
    }

    /// True when a file of the input names `method`, in any letter case: after `->`, `?->`
    /// or `::`, with spaces between or none, or as a whole string literal, which a callable
    /// or a relation's name is (P2R-401).
    fn input_names(&self, method: &[u8]) -> bool {
        let lower = method.to_ascii_lowercase();
        // Laravel's `__call` runs `scope<Name>` for `-><name>()`.
        let names: Vec<&[u8]> = match lower.strip_prefix(b"scope") {
            Some(scope) if !scope.is_empty() => vec![&lower, scope],
            _ => vec![&lower],
        };
        let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
        self.files.iter().any(|analysed| {
            let text = analysed.source.contents.to_ascii_lowercase();
            names.iter().any(|name| {
                (0..text.len()).any(|at| {
                    if !text[at..].starts_with(name) {
                        return false;
                    }
                    let end = at + name.len();
                    if text.get(end).is_some_and(|byte| word(*byte)) {
                        return false;
                    }
                    let before = &text[..at];
                    let quoted = matches!(
                        (before.last(), text.get(end)),
                        (Some(b'\''), Some(b'\'')) | (Some(b'"'), Some(b'"'))
                    );
                    let trimmed = before.trim_ascii_end();
                    quoted || trimmed.ends_with(b"->") || trimmed.ends_with(b"::")
                })
            })
        })
    }

    /// Refuses what keeps a model from converting: the reason it has no struct, and each
    /// method that leaves it the struct, except a relation method that P2R-470 admits and
    /// a getRouteKeyName that P2R-480 admits (P2R-401, P2R-472, P2R-482).
    pub(super) fn model_shape(&mut self, declaration: &Class<'_>) {
        let key = self.name_key(&declaration.name, declaration.name.value);
        let model = self.models.iter().find(|model| model.key == key);
        let reason = model.and_then(|model| model.fields.as_ref().err().cloned());
        let relations = model
            .map(|model| model.relations.clone())
            .unwrap_or_default();
        if let Some((span, message)) = reason {
            self.refuse(&span, message);
        }
        // PHP rejects these when it compiles the file, and Mago does not report them.
        if let Some(modifier) = classes::doubled_modifier(&declaration.modifiers) {
            self.refuse(modifier, classes::DOUBLED_MODIFIER);
        }
        let mut methods: HashSet<Vec<u8>> = HashSet::new();
        let mut properties: HashSet<&[u8]> = HashSet::new();
        // A method that keeps the struct still stops; one that takes it away is the reason
        // above, whose span holds this one (P2R-03).
        for member in declaration.members.iter() {
            match member {
                ClassLikeMember::Method(method)
                    if !methods.insert(method.name.value.to_ascii_lowercase()) =>
                {
                    self.refuse(
                        &method.name,
                        "PHP rejects a second method of one name in a class (P2R-401)",
                    );
                }
                ClassLikeMember::Method(method)
                    if !method.name.value.eq_ignore_ascii_case(b"casts") =>
                {
                    match relations.get(&method.name.value.to_ascii_lowercase()) {
                        // Left out of the output, as casts() is (P2R-470, P2R-480).
                        Some(Ok(())) => {}
                        Some(Err(message)) => self.refuse(&method.name, message.clone()),
                        // No converted code can run a method that no file names (P2R-401).
                        None if !self.input_names(method.name.value) => {}
                        None => self.refuse(
                            &method.name,
                            "a method of a model is not supported yet (P2R-401)",
                        ),
                    }
                }
                ClassLikeMember::Property(Property::Plain(plain)) => {
                    for item in plain.items.iter() {
                        if !properties.insert(item.variable().name) {
                            self.refuse(
                                item,
                                "PHP rejects a second property of one name in a class (P2R-401)",
                            );
                        }
                    }
                }
                // A trait of the input that a model uses is used (P2R-280).
                ClassLikeMember::TraitUse(trait_use) => {
                    for name in trait_use.trait_names.iter() {
                        let key = self.identifier_key(name);
                        self.used_traits.insert(key);
                    }
                }
                _ => {}
            }
        }
    }

    /// `#[derive(Clone, Debug)] pub struct M { .. }` of a model with a struct, and nothing
    /// for one without, which has stopped (P2R-401).
    pub(super) fn model_item(&self, index: usize, finders: Vec<String>) -> Vec<String> {
        let class = &self.classes[index];
        let has_struct = self
            .models
            .iter()
            .any(|model| model.key == class.key && model.fields.is_ok());
        if !has_struct {
            return Vec::new();
        }
        let name = &class.rust_name;
        let mut lines = vec!["#[derive(Clone, Debug)]".to_owned()];
        if class.fields.is_empty() {
            lines.push(format!("pub struct {name} {{}}"));
        } else {
            lines.push(format!("pub struct {name} {{"));
            for field in &class.fields {
                lines.push(format!(
                    "    pub {}: {},",
                    field.rust_name,
                    field.ty.owned()
                ));
            }
            lines.push("}".to_owned());
        }
        let uses = self.store_uses.get(&index);
        let model = self.models.iter().find(|model| model.key == class.key);
        let php_name = model.map_or("", |model| model.name.as_str());
        let sqlite = model.and_then(|model| {
            let fields = model.fields.as_ref().ok()?;
            let rules = model.store.as_ref().ok()?;
            Some((
                rules.table.as_str(),
                fields.as_slice(),
                (rules.soft_deletes, rules.timestamps),
            ))
        });
        match (sqlite, uses) {
            // Every model of an app can be bound by a route (P2R-714).
            (Some((table, fields, (soft_deletes, timestamps))), uses) if self.app => {
                let uses = uses.cloned().unwrap_or_default();
                lines.extend(app_store_lines(
                    name,
                    php_name,
                    (table, soft_deletes, timestamps),
                    fields,
                    &uses,
                ));
            }
            (_, Some(uses)) => lines.extend(store_lines(name, php_name, uses)),
            (_, None) => {}
        }
        // The finders, in their own `impl` block after the store (P2R-473).
        if !finders.is_empty() {
            lines.push(String::new());
            lines.push(format!("impl {name} {{"));
            for (at, finder) in finders.into_iter().enumerate() {
                if at > 0 {
                    lines.push(String::new());
                }
                lines.push(finder);
            }
            lines.push("}".to_owned());
        }
        lines
    }

    /// The converted lines of each finder of the model at `index`, in source order, each
    /// joined into one string (P2R-473).
    pub(super) fn model_finders(&mut self, declaration: &Class<'_>, index: usize) -> Vec<String> {
        let mut found = Vec::new();
        for member in declaration.members.iter() {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            let Some(at) = self.method_index(index, method.name.value) else {
                continue;
            };
            if let Some(lines) = self.method(method, index, at) {
                found.push(lines.join("\n"));
            }
        }
        found
    }

    /// `M::create([..])`, `M::find($id)`, their forms through `M::query()`, and
    /// `M::query()->where(..)->first()`, on a model with a struct; `None` when `node` is
    /// none of these, which then converts or stops as any other call (P2R-411 to P2R-414).
    pub(super) fn store_call(
        &mut self,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType)>> {
        if let Some(created) = self.relation_create(node) {
            if created.is_none() {
                self.record_refused(node);
            }
            return Some(created);
        }
        let Expression::Call(call) = node else {
            return None;
        };
        let (index, op, arguments, wheres, relation) = self.store_chain(call)?;
        // `paginate(<n>)` in a site reads the rows as `get()` does, then pages them
        // (P2R-798).
        let per_page = if op == StoreOp::Paginate {
            let literal = sole_argument(arguments).and_then(|argument| match argument {
                Expression::Literal(Literal::Integer(int)) => int.value.filter(|n| *n >= 1),
                _ => None,
            });
            match literal {
                Some(n) if self.site => Some(n),
                _ => {
                    self.refuse(
                        node,
                        "paginate() converts only in a site, with one int literal of 1 or more (P2R-798)",
                    );
                    self.record_refused(node);
                    return Some(None);
                }
            }
        } else {
            None
        };
        let op = if per_page.is_some() { StoreOp::Get } else { op };
        // A chain through a relation reads its rows from the relation's SQL (P2R-799).
        let through = match relation {
            Some(relation) => match self.relation_rows(call, node, relation, op, &wheres) {
                Some(rows) => Some(rows),
                None => {
                    self.record_refused(node);
                    return Some(None);
                }
            },
            None => None,
        };
        // `orderBy('id')` before `get()` sorts the rows by their unique id (P2R-719).
        // and `orderBy('<c>', ..)` or `orderByDesc('<c>')` by a field, stably, as SQLite
        // keeps ties in creation order (P2R-793).
        const ORDER: &str = "orderBy and orderByDesc convert only of a field of the struct, before get() (P2R-719, P2R-793)";
        let order = match self.store_order(call) {
            Ok(order) => order,
            Err(at) => {
                self.refuse(&at, ORDER);
                self.record_refused(node);
                return Some(None);
            }
        };
        let field = order.as_ref().map(|(column, descending)| {
            let field = self.classes[index]
                .fields
                .iter()
                .find(|field| field.php_name == column.as_bytes())
                .map(|field| field.rust_name.clone());
            (field, *descending)
        });
        let order = match field {
            None => None,
            Some((Some(field), descending)) if op == StoreOp::Get => Some((field, descending)),
            Some(_) => {
                self.refuse(node, ORDER);
                self.record_refused(node);
                return Some(None);
            }
        };
        // SQLite walks an index of the ordered column, backwards for `desc`, so equal values
        // come in falling id order there; a link on another indexed column may make it walk
        // that index instead (P2R-793).
        let indexed = |name: &str| {
            let key = &self.classes[index].key;
            self.models
                .iter()
                .find(|model| &model.key == key)
                .and_then(|model| model.fields.as_ref().ok())
                .is_some_and(|fields| {
                    fields
                        .iter()
                        .any(|field| field.column == name && field.indexed && name != "id")
                })
        };
        let walked = match (&order, relation) {
            (Some(_), None) => {
                let (column, descending) = self.store_order(call).ok().flatten()?;
                if indexed(&column) {
                    let mut other = None;
                    for link in &wheres {
                        let named = match link {
                            Link::Where(list) | Link::Null(list, _) => match list.arguments.first()
                            {
                                Some(Argument::Positional(first)) => string_literal(first.value),
                                _ => None,
                            },
                            _ => None,
                        };
                        match named {
                            Some(name) if name == column || !indexed(&name) => {}
                            _ => other = Some(()),
                        }
                    }
                    if other.is_some() {
                        self.refuse(
                            node,
                            format!("the order of rows with equal {column} depends on the index SQLite picks, because a link of this chain is not a where of a column without an index or of {column} itself (P2R-793)"),
                        );
                        self.record_refused(node);
                        return Some(None);
                    }
                }
                indexed(&column) && descending
            }
            _ => false,
        };
        let key = &self.classes[index].key;
        let model = self.models.iter().find(|model| &model.key == key)?;
        let store = model.store.clone();
        let observers = model.observers.clone();
        let clears_cache = model.clears_cache;
        let converted = match store {
            Err(reason) => {
                self.refuse(node, reason);
                None
            }
            Ok(_) if op == StoreOp::Create && clears_cache => {
                self.refuse(node, CLEARS_CACHE);
                None
            }
            Ok(_) if op == StoreOp::Create && !observers.is_empty() => {
                self.refuse(
                    node,
                    "this model has observers, whose creating, created, saving and saved methods Laravel runs on create and the store does not (P2R-461)",
                );
                None
            }
            // Mago's lookup finds an inherited or trait method in any letter case.
            Ok(_)
                if op != StoreOp::Create
                    && observers
                        .iter()
                        .any(|observer| self.codebase.method_exists(observer, b"retrieved")) =>
            {
                let observer = observers
                    .iter()
                    .find(|observer| self.codebase.method_exists(observer, b"retrieved"))
                    .and_then(|observer| self.codebase.get_class_like(observer))
                    .map(|class| class.original_name.to_string())
                    .unwrap_or_default();
                self.refuse(
                    node,
                    format!("the observer {observer} of this model has a retrieved method, which Laravel runs on every row it reads and the store does not (P2R-461)"),
                );
                None
            }
            // `get()` and `all()` give Eloquent's collection, which must be Laravel's
            // (P2R-440, P2R-441).
            Ok(_)
                if matches!(op, StoreOp::Get | StoreOp::All)
                    && !self.type_names.collections.contains(&COLLECTIONS[1]) =>
            {
                self.refuse(
                    node,
                    "get() and all() convert only with Laravel's Eloquent collection and its base class read by --include (P2R-441)",
                );
                None
            }
            Ok(_)
                if matches!(op, StoreOp::Get | StoreOp::All)
                    && per_page.is_none()
                    && !arguments.arguments.is_empty() =>
            {
                self.refuse(
                    node,
                    "get() and all() convert without a list of columns only, because Laravel then loads only those columns (P2R-441)",
                );
                None
            }
            Ok(store) => match op {
                StoreOp::Create => self.store_create(node, index, arguments, &store, None),
                StoreOp::Find | StoreOp::FindOrFail => self.store_find(node, index, arguments, op),
                StoreOp::First
                | StoreOp::Sole
                | StoreOp::FirstOrFail
                | StoreOp::Get
                | StoreOp::All => {
                    self.store_first(node, index, &wheres, &store, (op, through.clone()))
                }
                // No chain names it; `store_form` finds only the operations of `ALL`.
                StoreOp::Attached => None,
                // Read as `get()` above.
                StoreOp::Paginate => None,
            },
        };
        let converted = match (converted, order) {
            (Some((rows, ty)), Some((field, descending))) => {
                let compare = if walked {
                    format!("|a, b| b.{field}.cmp(&a.{field}).then_with(|| b.id.cmp(&a.id))")
                } else if descending {
                    format!("|a, b| b.{field}.cmp(&a.{field})")
                } else {
                    format!("|a, b| a.{field}.cmp(&b.{field})")
                };
                let rows = printer::expr(&rows, false);
                let sorted = format!("{{ let mut rows = {rows}; rows.sort_by({compare}); rows }}");
                Some((RExpr::Raw(sorted), ty))
            }
            (converted, _) => converted,
        };
        // The sorted rows, paged by the request's page (P2R-798).
        let converted = match (converted, per_page) {
            (Some((rows, RustType::Collection(row))), Some(n)) => Some((
                RExpr::Raw(format!(
                    "crate::php2rust::web::paginate({}, {n})",
                    printer::expr(&rows, false)
                )),
                RustType::Paginator(row),
            )),
            (converted, _) => converted,
        };
        // A form that throws converts as a call that throws (P2R-213, P2R-421).
        let converted = match converted {
            Some((call, ty)) if op.entry().throws => {
                self.uses_exceptions = true;
                self.laravel_exceptions = true;
                self.raised(node, call, true).map(|call| (call, ty))
            }
            other => other,
        };
        if converted.is_none() {
            self.record_refused(node);
        }
        Some(converted)
    }

    /// The `orderBy` of a store chain: `Some(true)` for `desc`; `Err` at an `orderBy` of
    /// another form than `orderBy('id')` or `orderBy('id', 'asc'|'desc')`, or a second one
    /// (P2R-719).
    fn store_order<'n>(
        &self,
        call: &'n Call<'_>,
    ) -> Result<Option<(String, bool)>, &'n MethodCall<'n>> {
        let Call::Method(call) = call else {
            return Ok(None);
        };
        let mut object = call.object;
        let mut order = None;
        while let Expression::Call(Call::Method(inner)) = object {
            let named = |name: &[u8]| {
                matches!(&inner.method, ClassLikeMemberSelector::Identifier(method)
                    if method.value.eq_ignore_ascii_case(name))
            };
            // `orderByDesc('<c>')` is `orderBy('<c>', 'desc')` (P2R-793).
            let (is_order, desc) = (named(b"orderBy"), named(b"orderByDesc"));
            if is_order || desc {
                let arguments: Vec<Option<String>> = inner
                    .argument_list
                    .arguments
                    .iter()
                    .map(|argument| match argument {
                        Argument::Positional(positional) => string_literal(positional.value),
                        _ => None,
                    })
                    .collect();
                let found = match arguments.as_slice() {
                    [Some(column)] => (column.clone(), desc),
                    [Some(column), Some(direction)] if is_order => {
                        match direction.to_ascii_lowercase().as_str() {
                            "asc" => (column.clone(), false),
                            "desc" => (column.clone(), true),
                            _ => return Err(inner),
                        }
                    }
                    _ => return Err(inner),
                };
                if order.is_some() {
                    return Err(inner);
                }
                order = Some(found);
            }
            object = inner.object;
        }
        Ok(order)
    }

    /// True when `call` is a whole chain of section 43, which throws (P2R-211, P2R-421).
    pub(super) fn store_throws(&self, call: &Call<'_>) -> bool {
        self.store_form(call)
            .is_some_and(|(_, op, _, _)| op.entry().throws)
    }

    /// The model's class index, the operation, its argument list, and the `where` and
    /// `when` links in source order, when `node` is one whole chain of sections 42 to 46.
    #[allow(clippy::type_complexity)]
    fn store_form<'n, 'a>(
        &self,
        node: &'n Call<'a>,
    ) -> Option<(usize, StoreOp, &'n ArgumentList<'a>, Vec<Link<'n, 'a>>)> {
        self.store_chain(node)
            .map(|(index, op, arguments, wheres, _)| (index, op, arguments, wheres))
    }

    /// `store_form`, with the relation call `$m-><relation>()` where the chain starts at one
    /// of P2R-786 rather than at `M::query()` (P2R-799).
    #[allow(clippy::type_complexity)]
    fn store_chain<'n, 'a>(
        &self,
        node: &'n Call<'a>,
    ) -> Option<(
        usize,
        StoreOp,
        &'n ArgumentList<'a>,
        Vec<Link<'n, 'a>>,
        Option<&'n MethodCall<'a>>,
    )> {
        let named = |selector: &ClassLikeMemberSelector<'_>, name: &[u8]| {
            matches!(selector, ClassLikeMemberSelector::Identifier(method)
                if method.value.eq_ignore_ascii_case(name))
        };
        let (method, arguments, class, object) = match node {
            Call::StaticMethod(call) => (&call.method, &call.argument_list, Some(call.class), None),
            Call::Method(call) => (&call.method, &call.argument_list, None, Some(call.object)),
            _ => return None,
        };
        // `paginate()` has no store function of its own (P2R-798).
        let op = StoreOp::ALL
            .into_iter()
            .chain([StoreOp::Paginate])
            .find(|op| named(method, op.entry().method))?;
        let mut wheres = Vec::new();
        // The relations each `with` link loads (P2R-786).
        let mut loads: Vec<Option<String>> = Vec::new();
        // The chain's root: `M::query()`'s class, or a relation call (P2R-799).
        let mut relation: Option<&'n MethodCall<'a>> = None;
        let class = match (class, object) {
            (Some(class), _) => Some(class),
            (None, Some(mut object)) => loop {
                match object {
                    Expression::Call(Call::Method(inner)) if named(&inner.method, b"where") => {
                        wheres.push(Link::Where(&inner.argument_list));
                        object = inner.object;
                    }
                    Expression::Call(Call::Method(inner)) if named(&inner.method, b"when") => {
                        wheres.push(Link::When(&inner.argument_list));
                        object = inner.object;
                    }
                    // An eager load issues the lazy read's SQL with `in (<id>)` (P2R-786).
                    Expression::Call(Call::Method(inner)) if named(&inner.method, b"with") => {
                        loads.push(match inner.argument_list.arguments.as_slice() {
                            [Argument::Positional(argument)] if argument.ellipsis.is_none() => {
                                string_literal(argument.value)
                            }
                            _ => None,
                        });
                        object = inner.object;
                    }
                    // P2R-795.
                    Expression::Call(Call::Method(inner)) if named(&inner.method, b"whereHas") => {
                        wheres.push(Link::Has(&inner.argument_list));
                        object = inner.object;
                    }
                    // P2R-475.
                    Expression::Call(Call::Method(inner))
                        if named(&inner.method, b"whereNull")
                            || named(&inner.method, b"whereNotNull") =>
                    {
                        let set = named(&inner.method, b"whereNotNull");
                        wheres.push(Link::Null(&inner.argument_list, set));
                        object = inner.object;
                    }
                    // `store_order` reads it (P2R-719, P2R-793).
                    Expression::Call(Call::Method(inner))
                        if named(&inner.method, b"orderBy")
                            || named(&inner.method, b"orderByDesc") =>
                    {
                        object = inner.object;
                    }
                    Expression::Call(Call::StaticMethod(inner))
                        if named(&inner.method, b"query")
                            && inner.argument_list.arguments.is_empty() =>
                    {
                        break Some(inner.class);
                    }
                    Expression::Call(Call::Method(inner))
                        if inner.argument_list.arguments.is_empty()
                            && self.relation_target(inner).is_some() =>
                    {
                        relation = Some(inner);
                        break None;
                    }
                    _ => return None,
                }
            },
            (None, None) => return None,
        };
        wheres.reverse();
        if !op.chain(
            object.is_some(),
            !wheres.is_empty(),
            !arguments.arguments.is_empty(),
        ) {
            return None;
        }
        let key = match (class, relation) {
            (Some(class), _) => self.class_key(class)?,
            (None, Some(call)) => self.relation_target(call)?,
            (None, None) => return None,
        };
        let index = self.classes.iter().position(|c| c.key == key && c.model)?;
        let model = self
            .models
            .iter()
            .find(|model| model.key == key && model.fields.is_ok())?;
        // Each `with` names a relation of P2R-786 of the model, in an app.
        let loaded = loads.iter().all(|load| {
            load.as_ref().is_some_and(|name| {
                let lower = name.to_ascii_lowercase().into_bytes();
                self.app
                    && model.belongs_to_many.contains_key(&lower)
                    && matches!(model.relations.get(&lower), Some(Ok(())))
            })
        });
        loaded.then_some((index, op, arguments, wheres, relation))
    }

    /// The rows of a chain that starts at `$m-><relation>()`: the relation's SQL, which
    /// `store_first` then filters by the links, for `get()` and `paginate()` after `where`,
    /// `whereNull`, `whereNotNull`, `orderBy` and `orderByDesc` links whose columns the pivot
    /// table does not have too (P2R-799).
    fn relation_rows(
        &mut self,
        call: &Call<'_>,
        node: &Expression<'_>,
        relation: &MethodCall<'_>,
        op: StoreOp,
        wheres: &[Link<'_, '_>],
    ) -> Option<RExpr> {
        const FORM: &str = "a chain through a relation converts only to get() or paginate(), after where, whereNull, whereNotNull, orderBy and orderByDesc links (P2R-799)";
        if op != StoreOp::Get {
            self.refuse(node, FORM);
            return None;
        }
        let mut columns: Vec<String> = Vec::new();
        for link in wheres {
            let (Link::Where(list) | Link::Null(list, _)) = link else {
                self.refuse(node, FORM);
                return None;
            };
            if let Some(Argument::Positional(first)) = list.arguments.first()
                && let Some(column) = string_literal(first.value)
            {
                columns.push(column);
            }
        }
        if let Ok(Some((column, _))) = self.store_order(call) {
            columns.push(column);
        }
        let ClassLikeMemberSelector::Identifier(name) = &relation.method else {
            return None;
        };
        let (rows, _, attached) =
            self.attached_rows(relation.object, name.value, false, node)??;
        let Some(pivot) = &attached.pivot_columns else {
            self.refuse(
                node,
                "the migrations do not tell the columns of this relation's pivot table, so the tool cannot tell whether the chain names a column ambiguously (P2R-799)",
            );
            return None;
        };
        // Laravel names a link's column bare, and the join then holds it twice.
        if let Some(column) = columns.iter().find(|column| pivot.contains(column)) {
            self.refuse(
                node,
                format!("the column {column} is in both tables of the relation's join, which SQLite refuses as ambiguous, so Laravel answers 500 (P2R-799)"),
            );
            return None;
        }
        Some(rows)
    }

    /// The lowercase name of the related model where `call` is `$m-><relation>()` of a
    /// relation of P2R-786 that P2R-470 admits, in an app (P2R-799).
    fn relation_target(&self, call: &MethodCall<'_>) -> Option<Vec<u8>> {
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return None;
        };
        if !self.app {
            return None;
        }
        let union = self.expression_type(call.object)?;
        let Ok(RustType::Class(parent)) = types::rust_type(union, &self.type_names) else {
            return None;
        };
        let parent = self.class_named(&parent)?;
        let lower = name.value.to_ascii_lowercase();
        let model = self
            .models
            .iter()
            .find(|model| model.key == self.classes[parent].key)?;
        let attached = model.belongs_to_many.get(&lower)?;
        matches!(model.relations.get(&lower), Some(Ok(()))).then(|| attached.related.clone())
    }

    /// True when the model of `key` empties the response cache after a write (P2R-463).
    fn clears_cache(&self, key: &[u8]) -> bool {
        self.models
            .iter()
            .any(|model| model.key == key && model.clears_cache)
    }

    /// `$m->save()` of a model of an app with the SQLite store, as its `store_save` (P2R-718);
    /// `None` when `call` is no such call.
    pub(super) fn model_save(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let named = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"save"));
        if !self.app || !named || !call.argument_list.arguments.is_empty() {
            return None;
        }
        let union = self.expression_type(call.object)?;
        let Ok(RustType::Class(name)) = types::rust_type(union, &self.type_names) else {
            return None;
        };
        let index = self.class_named(&name)?;
        let class = &self.classes[index];
        let stored = class.model
            && class.fields.iter().any(|field| field.php_name != b"id")
            && self
                .models
                .iter()
                .any(|model| model.key == class.key && model.store.is_ok() && model.fields.is_ok());
        if !stored {
            return None;
        }
        if self.clears_cache(&class.key.clone()) {
            self.refuse(node, CLEARS_CACHE);
            self.record_refused(node);
            return Some(None);
        }
        // Laravel writes the time of the save into `updated_at`, which a struct that keeps
        // the column would write back as it was read (P2R-405).
        let key = class.key.clone();
        let keeps_updated = self.models.iter().any(|model| {
            model.key == key
                && model.fields.as_ref().is_ok_and(|fields| {
                    fields
                        .iter()
                        .any(|field| field.kind == Kind::Date && field.column == "updated_at")
                })
        });
        if keeps_updated {
            self.refuse(
                node,
                "save() of a model whose struct keeps updated_at is not supported yet, because Laravel writes the time of the save there (P2R-405)",
            );
            self.record_refused(node);
            return Some(None);
        }
        let Some((object, _)) = self.expression(call.object) else {
            self.record_refused(node);
            return Some(None);
        };
        let save = RExpr::MethodCall(Box::new(object), "store_save".to_owned(), Vec::new());
        Some(Some((save, None)))
    }

    /// `$m-><relation>` of a relation of P2R-786, as the related model's rows from the SQL
    /// that Laravel's lazy read issues; `None` when `access` reads no such relation.
    pub(super) fn attached_read(
        &mut self,
        access: &PropertyAccess<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType)>> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return None;
        };
        // A property reads the relation of its exact name.
        self.attached_rows(access.object, name.value, true, node)
            .map(|rows| rows.map(|(rows, ty, _)| (rows, ty)))
    }

    /// The rows of the relation `name` of P2R-786 of the model that `object` holds, from the
    /// SQL of Laravel's lazy read, with the relation; `exact` asks for the name's letter case
    /// too. `None` when `object` has no such relation.
    pub(super) fn attached_rows(
        &mut self,
        object: &Expression<'_>,
        name: &[u8],
        exact: bool,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType, Attached)>> {
        if !self.app {
            return None;
        }
        let union = self.expression_type(object)?;
        let Ok(RustType::Class(parent)) = types::rust_type(union, &self.type_names) else {
            return None;
        };
        let parent = self.class_named(&parent)?;
        let lower = name.to_ascii_lowercase();
        let model = self
            .models
            .iter()
            .find(|model| model.key == self.classes[parent].key)?;
        let attached = model.belongs_to_many.get(&lower)?.clone();
        if (exact && attached.name != name) || !matches!(model.relations.get(&lower), Some(Ok(())))
        {
            return None;
        }
        let parent_key = foreign_key(&model.name);
        let related = self
            .models
            .iter()
            .find(|other| other.key == attached.related && other.fields.is_ok())?;
        let child_key = foreign_key(&related.name);
        let store = match &related.store {
            Ok(store) => store.clone(),
            Err(reason) => {
                let reason = reason.clone();
                self.refuse(node, reason);
                return Some(None);
            }
        };
        let index = self
            .classes
            .iter()
            .position(|class| class.key == attached.related && class.model)?;
        // Laravel joins the two snake names in sorted order (`joiningTable`).
        let mut segments = [
            parent_key.trim_end_matches("_id").to_owned(),
            child_key.trim_end_matches("_id").to_owned(),
        ];
        segments.sort();
        let pivot = segments.join("_");
        let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
        let (table, pivot_q) = (quoted(&store.table), quoted(&pivot));
        let mut columns = vec![
            format!("{table}.*"),
            format!(
                "{pivot_q}.{} as {}",
                quoted(&parent_key),
                quoted(&format!("pivot_{parent_key}"))
            ),
            format!(
                "{pivot_q}.{} as {}",
                quoted(&child_key),
                quoted(&format!("pivot_{child_key}"))
            ),
        ];
        if attached.timestamps {
            for column in ["created_at", "updated_at"] {
                columns.push(format!(
                    "{pivot_q}.{} as {}",
                    quoted(column),
                    quoted(&format!("pivot_{column}"))
                ));
            }
        }
        let mut sql = format!(
            "select {} from {table} inner join {pivot_q} on {table}.\"id\" = {pivot_q}.{} where {pivot_q}.{} = ?",
            columns.join(", "),
            quoted(&child_key),
            quoted(&parent_key)
        );
        if store.soft_deletes {
            sql.push_str(&format!(" and {table}.\"deleted_at\" is null"));
        }
        let Some((object, _)) = self.expression(object) else {
            self.record_refused(node);
            return Some(None);
        };
        self.store_uses
            .entry(index)
            .or_default()
            .insert(StoreOp::Attached);
        let rust_name = self.classes[index].rust_name.clone();
        let (rows, ty) = StoreOp::Attached.call(
            &rust_name,
            vec![
                RExpr::Str(sql),
                RExpr::Field(Box::new(object), "id".to_owned()),
            ],
        );
        Some(Some((rows, ty, attached)))
    }

    /// `$m-><relation>()->create([..])` of P2R-718, as the `create` of the related model with
    /// the foreign key set to `$m`'s `id`; `None` when `node` is no such call.
    fn relation_create(&mut self, node: &Expression<'_>) -> Option<Option<(RExpr, RustType)>> {
        let Expression::Call(Call::Method(call)) = node else {
            return None;
        };
        let named = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"create"));
        let Expression::Call(Call::Method(relation)) = unparenthesized(call.object) else {
            return None;
        };
        let ClassLikeMemberSelector::Identifier(name) = &relation.method else {
            return None;
        };
        if !self.app || !named || !relation.argument_list.arguments.is_empty() {
            return None;
        }
        let union = self.expression_type(relation.object)?;
        let Ok(RustType::Class(parent)) = types::rust_type(union, &self.type_names) else {
            return None;
        };
        let parent = self.class_named(&parent)?;
        let lower = name.value.to_ascii_lowercase();
        let model = self
            .models
            .iter()
            .find(|model| model.key == self.classes[parent].key)?;
        let related = model.has_many.get(&lower)?.clone();
        if !matches!(model.relations.get(&lower), Some(Ok(()))) {
            return None;
        }
        let key = foreign_key(&model.name);
        let index = self
            .classes
            .iter()
            .position(|class| class.key == related && class.model)?;
        let store = self
            .models
            .iter()
            .find(|model| model.key == related)?
            .store
            .clone();
        let store = match store {
            Ok(store) => store,
            Err(reason) => {
                self.refuse(node, reason);
                return Some(None);
            }
        };
        if self.clears_cache(&related) {
            self.refuse(node, CLEARS_CACHE);
            return Some(None);
        }
        let Some((object, _)) = self.expression(relation.object) else {
            return Some(None);
        };
        let parent_id = RExpr::Field(Box::new(object), "id".to_owned());
        Some(self.store_create(
            node,
            index,
            &call.argument_list,
            &store,
            Some((key, parent_id)),
        ))
    }

    /// `M::create([..])` as `M::store_create(M { .. })` (P2R-411), with the column `preset`
    /// of a relation set to its value (P2R-718).
    fn store_create(
        &mut self,
        node: &Expression<'_>,
        index: usize,
        arguments: &ArgumentList<'_>,
        store: &StoreRules,
        preset: Option<(String, RExpr)>,
    ) -> Option<(RExpr, RustType)> {
        let rules = match &store.create {
            Ok(rules) => rules,
            Err(reason) => {
                self.refuse(node, reason.clone());
                return None;
            }
        };
        let Some(Expression::Array(array)) = sole_argument(arguments).map(unparenthesized) else {
            self.refuse(
                node,
                "create converts only with one map of the row's values written [..] (P2R-411)",
            );
            return None;
        };
        let name = self.classes[index].rust_name.clone();
        let fields = self.classes[index].fields.clone();
        // The columns the struct keeps as dates (P2R-405).
        let key = &self.classes[index].key;
        let dates: HashSet<String> = self
            .models
            .iter()
            .find(|model| model.key == *key)
            .and_then(|model| model.fields.as_ref().ok())
            .map(|kept| {
                kept.iter()
                    .filter(|field| field.kind == Kind::Date)
                    .map(|field| field.column.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut values: Vec<(String, RExpr)> = Vec::new();
        let mut named: HashSet<Vec<u8>> = HashSet::new();
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(entry) = element else {
                self.refuse(element, "each value of create needs a string key (P2R-411)");
                return None;
            };
            let Some(column) = string_literal(entry.key) else {
                self.refuse(
                    entry.key,
                    "a key of create must be a string literal (P2R-411)",
                );
                return None;
            };
            if preset.as_ref().is_some_and(|(key, _)| *key == column) {
                self.refuse(
                    entry.key,
                    format!("the relation sets the key {column} from its parent, so create cannot name it (P2R-718)"),
                );
                return None;
            }
            let field = fields
                .iter()
                .find(|field| field.php_name == column.as_bytes() && column != "id");
            let Some(field) = field else {
                self.refuse(
                    entry.key,
                    format!("the key {column} names no field of the struct other than id, so create cannot store it (P2R-411)"),
                );
                return None;
            };
            if !named.insert(field.php_name.clone()) {
                // No input reaches this today: Mago reports duplicate-array-key at the same
                // key, and its line takes the place of this one.
                self.refuse(entry.key, "a key of create is written twice (P2R-411)");
                return None;
            }
            // With `$guarded = []`, Laravel fills no key that starts with `_` or holds a `.`.
            let fillable = match &rules.fillable {
                Some(keys) => keys.contains(&column),
                None => !column.starts_with('_') && !column.contains('.'),
            };
            if !fillable {
                self.refuse(
                    entry.key,
                    format!("Laravel does not fill the key {column}, so it drops it or, in strict mode, throws (P2R-411)"),
                );
                return None;
            }
            if let Some(reason) = store.retyped.get(&column) {
                self.refuse(entry.value, *reason);
                return None;
            }
            // Laravel stores a date in its own format (`fromDateTime`), which the value of a
            // field would not follow, and writes the timestamps itself (P2R-405).
            if dates.contains(&column) {
                self.refuse(
                    entry.key,
                    format!("create cannot name the date {column}, because Laravel stores a date in its own format (P2R-405)"),
                );
                return None;
            }
            let expr = self.store_value(entry.value, &field.ty)?;
            values.push((field.rust_name.clone(), expr));
        }
        if let Some((key, value)) = &preset {
            let Some(field) = fields.iter().find(|field| field.php_name == key.as_bytes()) else {
                self.refuse(
                    node,
                    format!("the relation sets the key {key}, which names no field of the related model's struct (P2R-718)"),
                );
                return None;
            };
            named.insert(field.php_name.clone());
            let value = if matches!(field.ty, RustType::Option(_)) {
                RExpr::Call("Some".to_owned(), vec![value.clone()])
            } else {
                value.clone()
            };
            values.push((field.rust_name.clone(), value));
        }
        for field in fields.iter().filter(|field| field.php_name != b"id") {
            if named.contains(&field.php_name) {
                continue;
            }
            let column = String::from_utf8_lossy(&field.php_name).into_owned();
            // The store writes the time of the create into a kept timestamp (P2R-411).
            if store.timestamps && (column == "created_at" || column == "updated_at") {
                let unset = if matches!(field.ty, RustType::Option(_)) {
                    RExpr::None
                } else {
                    RExpr::Str(String::new())
                };
                values.push((field.rust_name.clone(), unset));
                continue;
            }
            if !matches!(field.ty, RustType::Option(_)) || rules.defaults.contains(&column) {
                self.refuse(
                    node,
                    format!("create must name the field {column}, which cannot be null or whose column has a default that the created model would not read (P2R-411)"),
                );
                return None;
            }
            values.push((field.rust_name.clone(), RExpr::None));
        }
        values.push(("id".to_owned(), RExpr::Int(0)));
        self.store_uses
            .entry(index)
            .or_default()
            .insert(StoreOp::Create);
        Some(StoreOp::Create.call(&name, vec![RExpr::Struct(name.clone(), values)]))
    }

    /// A value of `create` for a field of type `ty`, of the field's PHP type, as the owned
    /// value the struct holds (P2R-411).
    fn store_value(&mut self, value: &Expression<'_>, ty: &RustType) -> Option<RExpr> {
        let (expr, found) = self.value(value, Some(ty))?;
        let null = matches!(
            unparenthesized(value),
            Expression::Literal(Literal::Null(_))
        );
        if !(null && matches!(ty, RustType::Option(_))) && !same_kind(&found, ty) {
            self.refuse(
                value,
                "a value of create must have the PHP type of its field, because Laravel keeps it as given (P2R-411)",
            );
            return None;
        }
        if nulls::null_for_plain(&found, ty) {
            self.refuse(
                value,
                "a value that may be null cannot go into a field that cannot be null (P2R-106)",
            );
            return None;
        }
        let expr = self.declared_value(value, expr, &found, ty)?;
        let expr = self.stored(value, expr, &found, value.span())?;
        Some(nulls::wrapped(expr, &found, ty))
    }

    /// `M::find($id)` as `M::store_find(id)`, and `findOrFail` as `M::store_find_or_fail(id)`
    /// (P2R-412, P2R-421).
    fn store_find(
        &mut self,
        node: &Expression<'_>,
        index: usize,
        arguments: &ArgumentList<'_>,
        op: StoreOp,
    ) -> Option<(RExpr, RustType)> {
        let Some(id) = sole_argument(arguments) else {
            self.refuse(
                node,
                "find and findOrFail convert only with one argument (P2R-412, P2R-421)",
            );
            return None;
        };
        let (expr, ty) = self.expression(id)?;
        if ty != RustType::I64 {
            self.refuse(
                id,
                "find and findOrFail convert only with an int id, which the store compares with the row's id (P2R-412, P2R-421)",
            );
            return None;
        }
        self.store_uses.entry(index).or_default().insert(op);
        Some(op.call(&self.classes[index].rust_name, vec![expr]))
    }

    /// `M::query()->where('c', $v)..->first()` as `M::store_first(|row: &M| ..)`, and the
    /// chain ended by `sole()`, `firstOrFail()` or `get()` as `M::store_sole(..)`,
    /// `M::store_first_or_fail(..)` or `M::store_get(..)`; `M::all()` and
    /// `M::query()->get()` as `M::store_all()` (P2R-413, P2R-421, P2R-441).
    fn store_first(
        &mut self,
        node: &Expression<'_>,
        index: usize,
        wheres: &[Link<'_, '_>],
        store: &StoreRules,
        (op, through): (StoreOp, Option<RExpr>),
    ) -> Option<(RExpr, RustType)> {
        let name = self.classes[index].rust_name.clone();
        let fields = self.classes[index].fields.clone();
        let mut tests: Vec<Condition> = Vec::new();
        let mut reads_now = false;
        // The SQL of each `whereHas` link's ids, read before the closure (P2R-795).
        let mut has: Vec<String> = Vec::new();
        for link in wheres {
            tests.push(match link {
                Link::Null(list, set) => {
                    Condition::Test(self.null_link(node, list, *set, &fields)?)
                }
                Link::Has(list) => {
                    has.push(self.has_link(node, list, index)?);
                    Condition::Test(StoreTest {
                        field: "id".to_owned(),
                        kind: TestKind::Within(has.len() - 1),
                        value: TestValue::Expr(RExpr::None),
                    })
                }
                Link::Where(list) if list.arguments.len() == 3 => {
                    reads_now = true;
                    Condition::Test(self.now_link(node, list, index)?)
                }
                Link::Where(list) => {
                    let (field, value) = self.where_field(node, list, &fields, store)?;
                    Condition::Test(self.store_compared(value, &field)?)
                }
                Link::When(list) => Condition::When(self.when_test(node, list, &fields, store)?),
            });
        }
        // A relation's rows, from its SQL in SQLite's order (P2R-799).
        if let (Some(rows), true) = (&through, tests.is_empty()) {
            return Some((
                rows.clone(),
                RustType::Collection(Box::new(RustType::Class(name))),
            ));
        }
        // `M::query()->get()` reads every row, as `M::all()` does (P2R-441).
        if tests.is_empty() {
            self.store_uses
                .entry(index)
                .or_default()
                .insert(StoreOp::All);
            return Some(StoreOp::All.call(&name, Vec::new()));
        }
        // The closure's names may not be names its values read (`$row->code`).
        let read: HashSet<String> = tests.iter().flat_map(Condition::words).collect();
        let fresh = |base: &str, taken: &[&str]| {
            (0..)
                .map(|n| {
                    if n == 0 {
                        base.to_owned()
                    } else {
                        // `r#type_1` is the plain name `type_1`, which a value may read.
                        format!("{}_{n}", base.trim_start_matches("r#"))
                    }
                })
                // `r#type` is the word `type` of a value's Rust form.
                .find(|name| {
                    !read.contains(name.trim_start_matches("r#")) && !taken.contains(&name.as_str())
                })
                .unwrap_or_default()
        };
        let row = fresh("row", &[]);
        let text = fresh("text", &[row.as_str()]);
        let now = fresh("now", &[row.as_str(), text.as_str()]);
        let mut sets: Vec<String> = Vec::new();
        for _ in &has {
            let mut taken = vec![row.as_str(), text.as_str(), now.as_str()];
            taken.extend(sets.iter().map(String::as_str));
            let set = fresh("ids", &taken);
            sets.push(set);
        }
        let condition = tests
            .into_iter()
            .map(|test| match test {
                Condition::Test(test) => test.rendered((&row, &text, &now, &sets), None),
                Condition::When(when) => {
                    let binding = fresh(&when.base, &[row.as_str(), text.as_str()]);
                    when.rendered(&row, &text, &binding)
                }
            })
            .reduce(|earlier, test| RExpr::Binary(Box::new(earlier), BinOp::And, Box::new(test)))?;
        let closure = RExpr::Closure(vec![format!("{row}: &{name}")], Box::new(condition));
        let (call, ty) = match through {
            // The relation's rows that the links keep, in their order (P2R-799).
            Some(rows) => (
                RExpr::Raw(format!(
                    "{}.into_iter().filter({}).collect::<Vec<{name}>>()",
                    printer::expr(&rows, true),
                    printer::expr(&closure, false)
                )),
                RustType::Collection(Box::new(RustType::Class(name.clone()))),
            ),
            None => {
                self.store_uses.entry(index).or_default().insert(op);
                op.call(&name, vec![closure])
            }
        };
        if !reads_now && has.is_empty() {
            return Some((call, ty));
        }
        let mut bindings = Vec::new();
        // Laravel binds `now()` once per query, written in the grammar's date format.
        if reads_now {
            let time = self.current_time(RExpr::Str("Y-m-d H:i:s".to_owned()));
            bindings.push(format!("let {now} = {};", printer::expr(&time, false)));
        }
        // Each `whereHas` link's ids, from the rows its `exists` matches (P2R-795).
        for (set, sql) in sets.iter().zip(&has) {
            bindings.push(format!(
                "let {set}: Vec<i64> = crate::php2rust::database::rows_with({}, [], |row| row.get(0));",
                printer::quote(sql)
            ));
        }
        let block = format!(
            "{{ {} {} }}",
            bindings.join(" "),
            printer::expr(&call, false)
        );
        Some((RExpr::Raw(block), ty))
    }

    /// The SQL of the ids that `whereHas('<relation>')` of a relation of P2R-786 matches:
    /// each id of the model's table that the pivot pairs with a row of the related table
    /// that Laravel's query reads (P2R-795).
    fn has_link(
        &mut self,
        node: &Expression<'_>,
        list: &ArgumentList<'_>,
        index: usize,
    ) -> Option<String> {
        const FORM: &str = "whereHas converts only of a string literal that names a belongsToMany relation of P2R-786, in an app (P2R-795)";
        let relation = match list.arguments.as_slice() {
            [Argument::Positional(argument)] if argument.ellipsis.is_none() => {
                string_literal(argument.value)
            }
            _ => None,
        };
        let key = self.classes[index].key.clone();
        let found = relation.and_then(|relation| {
            let model = self.models.iter().find(|model| model.key == key)?;
            let lower = relation.to_ascii_lowercase().into_bytes();
            let attached = model.belongs_to_many.get(&lower)?;
            if !self.app || !matches!(model.relations.get(&lower), Some(Ok(()))) {
                return None;
            }
            let related = self
                .models
                .iter()
                .find(|other| other.key == attached.related && other.fields.is_ok())?;
            let store = related.store.as_ref().ok()?;
            Some((
                foreign_key(&model.name),
                foreign_key(&related.name),
                store.table.clone(),
                store.soft_deletes,
            ))
        });
        let Some((parent_key, child_key, table, soft_deletes)) = found else {
            self.refuse(node, FORM);
            return None;
        };
        let mut segments = [
            parent_key.trim_end_matches("_id").to_owned(),
            child_key.trim_end_matches("_id").to_owned(),
        ];
        segments.sort();
        let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
        let (table, pivot) = (quoted(&table), quoted(&segments.join("_")));
        let mut sql = format!(
            "select {pivot}.{} from {table} inner join {pivot} on {table}.\"id\" = {pivot}.{}",
            quoted(&parent_key),
            quoted(&child_key)
        );
        if soft_deletes {
            sql.push_str(&format!(" where {table}.\"deleted_at\" is null"));
        }
        Some(sql)
    }

    /// The test of `whereNull('<c>')` (`set` false) or `whereNotNull('<c>')` (`set` true) on a
    /// nullable field (P2R-475).
    fn null_link(
        &mut self,
        node: &Expression<'_>,
        list: &ArgumentList<'_>,
        set: bool,
        fields: &[ParameterSignature],
    ) -> Option<StoreTest> {
        let field = match list.arguments.as_slice() {
            [Argument::Positional(column)] if column.ellipsis.is_none() => {
                string_literal(column.value).and_then(|column| {
                    fields
                        .iter()
                        .find(|field| {
                            field.php_name == column.as_bytes()
                                && matches!(field.ty, RustType::Option(_))
                        })
                        .cloned()
                })
            }
            _ => None,
        };
        let Some(field) = field else {
            self.refuse(
                node,
                "whereNull and whereNotNull convert only of a string literal that names a nullable field of the struct (P2R-475)",
            );
            return None;
        };
        Some(StoreTest {
            field: field.rust_name,
            kind: if set {
                TestKind::IsSome
            } else {
                TestKind::IsNone
            },
            value: TestValue::Expr(RExpr::None),
        })
    }

    /// The test of `where('<c>', '<op>', now())` on a date field of P2R-405 (P2R-475).
    fn now_link(
        &mut self,
        node: &Expression<'_>,
        list: &ArgumentList<'_>,
        index: usize,
    ) -> Option<StoreTest> {
        const FORM: &str = "where with an operator converts only as where('<column>', '<op>', now()) of a date field, with <, <=, > or >= (P2R-475)";
        let [
            Argument::Positional(column),
            Argument::Positional(operator),
            Argument::Positional(value),
        ] = list.arguments.as_slice()
        else {
            self.refuse(node, FORM);
            return None;
        };
        let op = match string_literal(operator.value).as_deref() {
            Some("<") => Some(BinOp::Lt),
            Some("<=") => Some(BinOp::Le),
            Some(">") => Some(BinOp::Gt),
            Some(">=") => Some(BinOp::Ge),
            _ => None,
        };
        let now = matches!(value.value, Expression::Call(Call::Function(call))
            if call.argument_list.arguments.is_empty() && self.calls_built_in(call, b"now"));
        let key = self.classes[index].key.clone();
        let dated = string_literal(column.value).and_then(|column| {
            self.models
                .iter()
                .find(|model| model.key == key)
                .and_then(|model| model.fields.as_ref().ok())
                .and_then(|fields| {
                    fields
                        .iter()
                        .find(|field| field.kind == Kind::Date && field.column == column)
                })
                .map(|field| (field.rust_name.clone(), field.nullable))
        });
        let unpacked = [column, operator, value]
            .iter()
            .any(|argument| argument.ellipsis.is_some());
        let (Some((field, nullable)), Some(op), true, false) = (dated, op, now, unpacked) else {
            self.refuse(node, FORM);
            return None;
        };
        Some(StoreTest {
            field,
            kind: TestKind::Compared(op, nullable),
            value: TestValue::Now,
        })
    }

    /// The field and the value of one `where('<c>', $v)`, with a problem recorded when it
    /// takes another form (P2R-413).
    pub(super) fn where_field<'l, 'a>(
        &mut self,
        node: &Expression<'_>,
        list: &'l ArgumentList<'a>,
        fields: &[ParameterSignature],
        store: &StoreRules,
    ) -> Option<(ParameterSignature, &'l Expression<'a>)> {
        let [Argument::Positional(column), Argument::Positional(value)] = list.arguments.as_slice()
        else {
            self.refuse(
                node,
                "where converts only with a column and a value (P2R-413)",
            );
            return None;
        };
        if column.ellipsis.is_some() || value.ellipsis.is_some() {
            self.refuse(
                node,
                "where converts only with a column and a value (P2R-413)",
            );
            return None;
        }
        let field = string_literal(column.value).and_then(|column| {
            fields
                .iter()
                .find(|field| field.php_name == column.as_bytes())
                .cloned()
        });
        let Some(field) = field else {
            self.refuse(
                column.value,
                "the column of where must be a string literal that names a field of the struct (P2R-413)",
            );
            return None;
        };
        if let Some(reason) = store
            .retyped
            .get(String::from_utf8_lossy(&field.php_name).as_ref())
        {
            self.refuse(value.value, *reason);
            return None;
        }
        Some((field, value.value))
    }

    /// The test of one `where`: the row's field against a value that reads the same each
    /// time the closure runs (P2R-413).
    fn store_compared(
        &mut self,
        value: &Expression<'_>,
        field: &ParameterSignature,
    ) -> Option<StoreTest> {
        if !steady(value) {
            self.refuse(
                value,
                "the value of where must be a variable, a literal or a property read of one, which reads the same each time the store compares a row (P2R-413)",
            );
            return None;
        }
        if let Some(test) = self.null_test(value, field) {
            return test;
        }
        let (expr, found) = self.expression(value)?;
        self.compared_test(value, field, TestValue::Expr(expr), &found)
    }

    /// The test of `where('<c>', null)`, `None` for any other value (P2R-413).
    pub(super) fn null_test(
        &mut self,
        value: &Expression<'_>,
        field: &ParameterSignature,
    ) -> Option<Option<StoreTest>> {
        if !matches!(
            unparenthesized(value),
            Expression::Literal(Literal::Null(_))
        ) {
            return None;
        }
        if !matches!(field.ty, RustType::Option(_)) {
            self.refuse(
                value,
                "null in where needs a field that may be null (P2R-413)",
            );
            return Some(None);
        }
        Some(Some(StoreTest {
            field: field.rust_name.clone(),
            kind: TestKind::IsNone,
            value: TestValue::Expr(RExpr::None),
        }))
    }

    /// The test of the field against a value of the type `found`, which must have the PHP
    /// type of the field and not be null (P2R-413).
    pub(super) fn compared_test(
        &mut self,
        node: &Expression<'_>,
        field: &ParameterSignature,
        value: TestValue,
        found: &RustType,
    ) -> Option<StoreTest> {
        if matches!(found, RustType::Option(_)) || !same_kind(found, &field.ty) {
            self.refuse(
                node,
                "the value of where must have the PHP type of its field and not be null (P2R-413)",
            );
            return None;
        }
        let kind = match &field.ty {
            RustType::Option(inner) if **inner == RustType::String => TestKind::TextEq,
            RustType::Option(_) => TestKind::SomeEq,
            _ => TestKind::Eq,
        };
        Some(StoreTest {
            field: field.rust_name.clone(),
            kind,
            value,
        })
    }

    /// True when `object` has a model type, whose attributes this section only reads
    /// (P2R-404).
    pub(super) fn model_object(&self, object: &Expression<'_>) -> bool {
        let Some(union) = self.expression_type(object) else {
            return false;
        };
        matches!(types::rust_type(union, &self.type_names), Ok(RustType::Class(name))
            if self.class_named(&name).is_some_and(|index| self.classes[index].model))
    }
}

/// The problem of a value for a `String` field of a column that is not text (P2R-411,
/// P2R-413).
const CLEARS_CACHE: &str = "this model empties the response cache in booted() after a write, which the store does not do (P2R-463)";
const NUMERIC_TEXT: &str = "the field is a string cast of a column that is not text, which SQLite stores by the column's type, so the value reads back as another string (P2R-411, P2R-413)";
const REAL_INT: &str = "the field is an int cast of a float or double column, which SQLite stores as REAL, so an int above 2^53 reads back rounded (P2R-411, P2R-413)";

/// The test of one `where`, before the closure's names are chosen (P2R-413).
pub(super) struct StoreTest {
    field: String,
    kind: TestKind,
    value: TestValue,
}

/// The value a `where` compares with: an expression, or the value of a `when` link that
/// its callback's second parameter stands for, alone or through one of its fields
/// (P2R-451).
pub(super) enum TestValue {
    Expr(RExpr),
    Bound(Option<String>),
    /// The current time that the query reads once (P2R-475).
    Now,
}

/// One `where` or `when` link of a store chain, in source order (P2R-413, P2R-451).
pub(super) enum Link<'n, 'a> {
    Where(&'n ArgumentList<'a>),
    When(&'n ArgumentList<'a>),
    /// `whereNull` (false) or `whereNotNull` (true) of P2R-475.
    Null(&'n ArgumentList<'a>, bool),
    /// `whereHas('<relation>')` of P2R-795.
    Has(&'n ArgumentList<'a>),
}

/// One condition of the store closure (P2R-413, P2R-452).
enum Condition {
    Test(StoreTest),
    When(filters::WhenTest),
}

impl Condition {
    /// The names the condition's values read, which the closure's names avoid.
    fn words(&self) -> Vec<String> {
        match self {
            Condition::Test(test) => test.words(),
            Condition::When(when) => when.words(),
        }
    }
}

enum TestKind {
    /// `where('c', null)` on a nullable field.
    IsNone,
    /// `whereNotNull('c')` on a nullable field (P2R-475).
    IsSome,
    /// The stored text of a date against the current time, with the field's nullability
    /// (P2R-475).
    Compared(BinOp, bool),
    /// The row's id among the ids that the query read before the closure, by its number
    /// (P2R-795).
    Within(usize),
    Eq,
    /// A value for a nullable field that is not text.
    SomeEq,
    /// A value for a nullable `String` field, which compares with a `&str` or a `String`.
    TextEq,
}

impl StoreTest {
    /// True when the value is a `when` link's value (P2R-451).
    pub(super) fn binds(&self) -> bool {
        matches!(self.value, TestValue::Bound(_))
    }

    /// The names the value reads.
    pub(super) fn words(&self) -> Vec<String> {
        match &self.value {
            TestValue::Expr(expr) => variables_read(expr),
            TestValue::Bound(_) | TestValue::Now => Vec::new(),
        }
    }

    /// The test in Rust, where `bound` is what a `when` link's value is named inside its
    /// condition.
    pub(super) fn rendered(
        self,
        (row, text, now, sets): (&str, &str, &str, &[String]),
        bound: Option<&RExpr>,
    ) -> RExpr {
        let read = RExpr::Field(Box::new(RExpr::Var(row.to_owned())), self.field);
        let value = Box::new(match (self.value, bound) {
            (TestValue::Expr(expr), _) => expr,
            (TestValue::Now, _) => RExpr::Raw(format!("{now}.as_str()")),
            (TestValue::Bound(None), Some(bound)) => bound.clone(),
            (TestValue::Bound(Some(field)), Some(bound)) => {
                RExpr::Field(Box::new(bound.clone()), field)
            }
            // A bound value appears only inside a `when` condition.
            (TestValue::Bound(_), None) => RExpr::None,
        });
        match self.kind {
            TestKind::IsNone => RExpr::MethodCall(Box::new(read), "is_none".to_owned(), Vec::new()),
            TestKind::IsSome => RExpr::MethodCall(Box::new(read), "is_some".to_owned(), Vec::new()),
            TestKind::Within(at) => RExpr::MethodCall(
                Box::new(RExpr::Var(sets[at].clone())),
                "contains".to_owned(),
                vec![RExpr::Ref(Box::new(read))],
            ),
            // SQL's comparison with NULL is not true, so a null date passes no test.
            TestKind::Compared(op, true) => {
                let read = RExpr::MethodCall(Box::new(read), "as_deref".to_owned(), Vec::new());
                let test = RExpr::Binary(Box::new(RExpr::Var(text.to_owned())), op, value);
                RExpr::MethodCall(
                    Box::new(read),
                    "is_some_and".to_owned(),
                    vec![RExpr::Closure(vec![text.to_owned()], Box::new(test))],
                )
            }
            TestKind::Compared(op, false) => {
                let read = RExpr::MethodCall(Box::new(read), "as_str".to_owned(), Vec::new());
                RExpr::Binary(Box::new(read), op, value)
            }
            TestKind::Eq => RExpr::Binary(Box::new(read), BinOp::Eq, value),
            TestKind::SomeEq => {
                RExpr::Binary(Box::new(read), BinOp::Eq, Box::new(RExpr::Some(value)))
            }
            TestKind::TextEq => {
                let read = RExpr::MethodCall(Box::new(read), "as_ref".to_owned(), Vec::new());
                let test =
                    RExpr::Binary(Box::new(RExpr::Raw(format!("*{text}"))), BinOp::Eq, value);
                RExpr::MethodCall(
                    Box::new(read),
                    "is_some_and".to_owned(),
                    vec![RExpr::Closure(vec![text.to_owned()], Box::new(test))],
                )
            }
        }
    }
}

/// Every name in the debug form of `expr`: the variables it reads, also those inside raw
/// Rust text, and more, which only makes a closure name take a suffix it did not need.
pub(super) fn variables_read(expr: &RExpr) -> Vec<String> {
    format!("{expr:?}")
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The operation of a form of sections 42 to 46. The order of the variants is the order of
/// the functions in the store's `impl` block, which a set of them keeps (P2R-410).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum StoreOp {
    Create,
    Find,
    First,
    Get,
    All,
    Sole,
    FirstOrFail,
    FindOrFail,
    /// The rows of a relation of P2R-786, in an app's store only; no chain names it.
    Attached,
    /// `paginate(<n>)`, which `store_call` reads as `get()` and then pages (P2R-798).
    Paginate,
}

/// The facts of one store operation, which its call and its store function share.
struct StoreEntry {
    /// The PHP method, in lower case.
    method: &'static [u8],
    /// The store function that the call names and the `impl` block declares.
    function: &'static str,
    /// True for an operation that throws one of Laravel's exceptions (P2R-421).
    throws: bool,
    gives: StoreGives,
}

/// What a store function gives; one that throws gives `Result<.., PhpException>` and its
/// call the value inside (P2R-421).
#[derive(Clone, Copy)]
enum StoreGives {
    /// The row.
    Row,
    /// The row, or `None` when no row matches.
    OptionalRow,
    /// Laravel's collection of the rows (P2R-440).
    Rows,
}

impl StoreOp {
    const ALL: [StoreOp; 8] = [
        StoreOp::Create,
        StoreOp::Find,
        StoreOp::First,
        StoreOp::Get,
        StoreOp::All,
        StoreOp::Sole,
        StoreOp::FirstOrFail,
        StoreOp::FindOrFail,
    ];

    fn entry(self) -> StoreEntry {
        let (method, function, throws, gives): (&'static [u8], _, _, _) = match self {
            StoreOp::Create => (b"create", "store_create", false, StoreGives::Row),
            StoreOp::Find => (b"find", "store_find", false, StoreGives::OptionalRow),
            StoreOp::First => (b"first", "store_first", false, StoreGives::OptionalRow),
            StoreOp::Get => (b"get", "store_get", false, StoreGives::Rows),
            StoreOp::All => (b"all", "store_all", false, StoreGives::Rows),
            StoreOp::Sole => (b"sole", "store_sole", true, StoreGives::Row),
            StoreOp::FirstOrFail => (b"firstorfail", "store_first_or_fail", true, StoreGives::Row),
            StoreOp::FindOrFail => (b"findorfail", "store_find_or_fail", true, StoreGives::Row),
            StoreOp::Attached => (b"", "store_attached", false, StoreGives::Rows),
            StoreOp::Paginate => (b"paginate", "store_get", false, StoreGives::Rows),
        };
        StoreEntry {
            method,
            function,
            throws,
            gives,
        }
    }

    /// True when the operation converts in this chain: through `query()` or on the class,
    /// after `where` and `when` links or none, with arguments or none.
    fn chain(self, query: bool, links: bool, arguments: bool) -> bool {
        match self {
            // `get()` comes through `query()`, after any number of `where`, and `M::all()`
            // on the class; `store_call` refuses the columns to load (P2R-441).
            StoreOp::Get | StoreOp::Paginate => query,
            StoreOp::All => !query,
            // `first`, `sole` and `firstOrFail` follow one `where` or `when` link or more
            // (P2R-451). `M::first()` is no form; `first` comes only through `query()`, and
            // without the columns to load, which would leave the others unread.
            StoreOp::First | StoreOp::Sole | StoreOp::FirstOrFail => query && links && !arguments,
            // The others follow no link (P2R-451).
            StoreOp::Create | StoreOp::Find | StoreOp::FindOrFail => !links,
            StoreOp::Attached => false,
        }
    }

    /// The call of the store function of model `name` with `arguments`, and its type.
    fn call(self, name: &str, arguments: Vec<RExpr>) -> (RExpr, RustType) {
        let entry = self.entry();
        let row = RustType::Class(name.to_owned());
        let ty = match entry.gives {
            StoreGives::Row => row,
            StoreGives::OptionalRow => RustType::Option(Box::new(row)),
            StoreGives::Rows => RustType::Collection(Box::new(row)),
        };
        (
            RExpr::Call(format!("{name}::{}", entry.function), arguments),
            ty,
        )
    }

    /// The store function of model `name`, whose PHP class is `php_name`, as the `impl`
    /// block declares it, with the name and the type of its call.
    fn declared(self, name: &str, php_name: &str) -> Vec<String> {
        let entry = self.entry();
        let gives = self.call(name, Vec::new()).1.owned();
        let gives = if entry.throws {
            format!("Result<{gives}, PhpException>")
        } else {
            gives
        };
        let matches = format!("matches: impl Fn(&{name}) -> bool");
        // Laravel's messages name the model as `get_class()` gives it (P2R-421).
        let missing = printer::quote(throws::MODEL_NOT_FOUND);
        let doubled = printer::quote(throws::MULTIPLE_RECORDS);
        let none = printer::quote(&format!("No query results for model [{php_name}]."));
        let (parameters, body) = match self {
            StoreOp::Create => (
                format!("mut row: {name}"),
                vec![
                    format!("        {name}::store_rows().with_borrow_mut(|rows| {{"),
                    "            row.id = rows.len() as i64 + 1;".to_owned(),
                    "            rows.push(row.clone());".to_owned(),
                    "            row".to_owned(),
                    "        })".to_owned(),
                ],
            ),
            StoreOp::Find => (
                "id: i64".to_owned(),
                vec![format!("        {name}::store_rows().with_borrow(|rows| rows.iter().find(|row| row.id == id).cloned())")],
            ),
            StoreOp::First => (
                matches,
                vec![format!("        {name}::store_rows().with_borrow(|rows| rows.iter().find(|row| matches(row)).cloned())")],
            ),
            StoreOp::Get => (
                matches,
                vec![format!("        {name}::store_rows().with_borrow(|rows| rows.iter().filter(|row| matches(row)).cloned().collect())")],
            ),
            StoreOp::All => (
                String::new(),
                vec![format!("        {name}::store_rows().with_borrow(|rows| rows.clone())")],
            ),
            StoreOp::Sole => (
                matches,
                vec![
                    format!("        {name}::store_rows().with_borrow(|rows| {{"),
                    "            let mut found = rows.iter().filter(|row| matches(row));".to_owned(),
                    "            match (found.next(), found.next()) {".to_owned(),
                    "                (Some(row), None) => Ok(row.clone()),".to_owned(),
                    format!("                (None, _) => Err(PhpException::new({missing}, {none}, 0)),"),
                    format!("                (Some(_), Some(_)) => Err(PhpException::new({doubled}, \"2 records were found.\", 0)),"),
                    "            }".to_owned(),
                    "        })".to_owned(),
                ],
            ),
            StoreOp::FirstOrFail => (
                matches,
                vec![
                    format!("        {name}::store_rows()"),
                    "            .with_borrow(|rows| rows.iter().find(|row| matches(row)).cloned())".to_owned(),
                    format!("            .ok_or_else(|| PhpException::new({missing}, {none}, 0))"),
                ],
            ),
            StoreOp::FindOrFail => {
                let with_id =
                    printer::quote(&format!("No query results for model [{php_name}] {{id}}"));
                (
                    "id: i64".to_owned(),
                    vec![
                        format!("        {name}::store_rows()"),
                        "            .with_borrow(|rows| rows.iter().find(|row| row.id == id).cloned())".to_owned(),
                        format!("            .ok_or_else(|| PhpException::new({missing}, &format!({with_id}), 0))"),
                    ],
                )
            }
            // `app_store_lines` writes it, with the row's columns (P2R-786).
            StoreOp::Attached => unreachable!("only an app's store holds store_attached"),
            // `store_call` reads it as `get()`, which the store records (P2R-798).
            StoreOp::Paginate => unreachable!("paginate() reads its rows through store_get"),
        };
        let mut lines = vec![
            String::new(),
            format!("    pub fn {}({parameters}) -> {gives} {{", entry.function),
        ];
        lines.extend(body);
        lines.push("    }".to_owned());
        lines
    }
}

/// The one positional argument of `list`.
fn sole_argument<'l, 'a>(list: &'l ArgumentList<'a>) -> Option<&'l Expression<'a>> {
    match list.arguments.as_slice() {
        [Argument::Positional(argument)] if argument.ellipsis.is_none() => Some(argument.value),
        _ => None,
    }
}

/// True when `found`, a value's type, holds the kind of `field`'s type: `int`, `string` or
/// `bool`, ignoring null (P2R-411, P2R-413).
fn same_kind(found: &RustType, field: &RustType) -> bool {
    let kind = |ty: &RustType| match ty.inner() {
        RustType::I64 => 1,
        RustType::String => 2,
        RustType::Bool => 3,
        _ => 0,
    };
    kind(found) != 0 && kind(found) == kind(field)
}

/// True for a value that reads the same each time it is read: a variable, a literal (a
/// negative number included), or a property read of such a value (P2R-413).
pub(super) fn steady(value: &Expression<'_>) -> bool {
    match unparenthesized(value) {
        Expression::Variable(Variable::Direct(_)) | Expression::Literal(_) => true,
        Expression::UnaryPrefix(unary) => {
            matches!(unary.operator, UnaryPrefixOperator::Negation(_))
                && matches!(
                    unparenthesized(unary.operand),
                    Expression::Literal(Literal::Integer(_) | Literal::Float(_))
                )
        }
        Expression::Access(Access::Property(access)) => {
            matches!(&access.property, ClassLikeMemberSelector::Identifier(_))
                && steady(access.object)
        }
        _ => false,
    }
}

/// The `impl` block of a model's store, with only the functions its code calls, because
/// rustc warns about the others (P2R-50, P2R-410). The paths start with `::std`, because a
/// namespace `Std` gives the crate a module `std`.
fn store_lines(name: &str, php_name: &str, uses: &BTreeSet<StoreOp>) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!("impl {name} {{"),
        format!(
            "    fn store_rows() -> &'static ::std::thread::LocalKey<::std::cell::RefCell<Vec<{name}>>> {{"
        ),
        "        thread_local! {".to_owned(),
        format!(
            "            static ROWS: ::std::cell::RefCell<Vec<{name}>> = const {{ ::std::cell::RefCell::new(Vec::new()) }};"
        ),
        "        }".to_owned(),
        "        &ROWS".to_owned(),
        "    }".to_owned(),
    ];
    for op in uses {
        lines.extend(op.declared(name, php_name));
    }
    lines.push("}".to_owned());
    lines
}

/// The store of an app's model, in the SQLite database of the crate's `database` module:
/// the same functions as `store_lines` gives, reading the rows of `table` as Laravel's
/// query without `orderBy` does and writing a created row with `insert` (P2R-704).
fn app_store_lines(
    name: &str,
    php_name: &str,
    (table, soft_deletes, timestamps): (&str, bool, bool),
    fields: &[Field],
    uses: &BTreeSet<StoreOp>,
) -> Vec<String> {
    // Laravel's grammar quotes a name in double quotes and doubles a double quote in it.
    let quoted = |column: &str| format!("\"{}\"", column.replace('"', "\"\""));
    let reads: Vec<String> = fields
        .iter()
        .map(|field| {
            format!(
                "{}: row.get({})?",
                field.rust_name,
                printer::quote(&field.column)
            )
        })
        .collect();
    let mut lines = vec![String::new(), format!("impl {name} {{")];
    // Laravel's implicit binding binds the path's text, whose affinity SQLite decides
    // (P2R-714).
    lines.extend([
        format!("    pub fn store_bound(key: &str) -> Option<{name}> {{"),
        format!(
            "        crate::php2rust::database::bound({}, key, |row| Ok({name} {{ {} }}))",
            printer::quote(&format!(
                "select * from {} where \"id\" = ?1 limit 1",
                quoted(table)
            )),
            reads.join(", ")
        ),
        "    }".to_owned(),
    ]);
    // Laravel's `save()` of a model it read writes the changed fields; the others hold the
    // values read, so writing every field leaves the same row (P2R-718).
    let written: Vec<&Field> = fields.iter().filter(|field| field.column != "id").collect();
    if !written.is_empty() {
        let sets: Vec<String> = written
            .iter()
            .enumerate()
            .map(|(at, field)| format!("{} = ?{}", quoted(&field.column), at + 1))
            .collect();
        let update = format!(
            "update {} set {} where \"id\" = ?{}",
            quoted(table),
            sets.join(", "),
            written.len() + 1
        );
        let values: Vec<String> = written
            .iter()
            .map(|field| format!("self.{}", field.rust_name))
            .chain(["self.id".to_owned()])
            .collect();
        lines.extend([
            "    pub fn store_save(&self) {".to_owned(),
            "        crate::php2rust::database::connection()".to_owned(),
            format!(
                "            .execute({}, ::rusqlite::params![{}])",
                printer::quote(&update),
                values.join(", ")
            ),
            "            .expect(\"an update of a table that artisan migrate made\");".to_owned(),
            "    }".to_owned(),
        ]);
    }
    // `store_create` writes without reading, so a store that only creates reads no rows.
    if uses
        .iter()
        .any(|op| !matches!(op, StoreOp::Create | StoreOp::Attached))
    {
        lines.extend([
            format!("    fn store_rows() -> crate::php2rust::database::Rows<{name}> {{"),
            format!(
                "        crate::php2rust::database::rows({}, |row| Ok({name} {{ {} }}))",
                // Laravel's queries of a SoftDeletes model skip a row whose deleted_at is
                // set, which another process, such as the admin, writes (P2R-794).
                printer::quote(&if soft_deletes {
                    format!(
                        "select * from {} where {}.\"deleted_at\" is null",
                        quoted(table),
                        quoted(table)
                    )
                } else {
                    format!("select * from {}", quoted(table))
                }),
                reads.join(", ")
            ),
            "    }".to_owned(),
        ]);
    }
    for op in uses {
        // The rows of a relation, from the SQL that Laravel's read issues (P2R-786).
        if *op == StoreOp::Attached {
            lines.extend([
                String::new(),
                format!("    pub fn store_attached(sql: &str, id: i64) -> Vec<{name}> {{"),
                format!(
                    "        crate::php2rust::database::rows_with(sql, [id], |row| Ok({name} {{ {} }}))",
                    reads.join(", ")
                ),
                "    }".to_owned(),
            ]);
            continue;
        }
        if *op != StoreOp::Create {
            lines.extend(op.declared(name, php_name));
            continue;
        }
        let written: Vec<&Field> = fields.iter().filter(|field| field.column != "id").collect();
        // Laravel writes the time of the create into both timestamps, in the field the struct
        // keeps or else in the column alone (P2R-411).
        let stamps: &[&str] = if timestamps {
            &["created_at", "updated_at"]
        } else {
            &[]
        };
        let mut columns: Vec<String> = written.iter().map(|field| quoted(&field.column)).collect();
        let mut values: Vec<String> = written
            .iter()
            .map(|field| format!("row.{}", field.rust_name))
            .collect();
        let mut stamped = Vec::new();
        for stamp in stamps {
            match fields.iter().find(|field| field.column == *stamp) {
                Some(field) => stamped.push(format!(
                    "        row.{} = {};",
                    field.rust_name,
                    if field.nullable {
                        "Some(now.clone())"
                    } else {
                        "now.clone()"
                    }
                )),
                None => {
                    columns.push(quoted(stamp));
                    values.push("now".to_owned());
                }
            }
        }
        let insert = if columns.is_empty() {
            format!("insert into {} default values", quoted(table))
        } else {
            let places: Vec<String> = (1..=columns.len()).map(|at| format!("?{at}")).collect();
            format!(
                "insert into {} ({}) values ({})",
                quoted(table),
                columns.join(", "),
                places.join(", ")
            )
        };
        lines.extend([
            String::new(),
            format!("    pub fn store_create(mut row: {name}) -> {name} {{"),
        ]);
        if timestamps {
            lines.push("        let now = crate::php2rust::database::now_text();".to_owned());
        }
        lines.extend(stamped);
        lines.extend([
            "        let connection = crate::php2rust::database::connection();".to_owned(),
            "        connection".to_owned(),
            format!(
                "            .execute({}, ::rusqlite::params![{}])",
                printer::quote(&insert),
                values.join(", ")
            ),
            "            .expect(\"an insert into a table that artisan migrate made\");".to_owned(),
            "        row.id = connection.last_insert_rowid();".to_owned(),
            "        row".to_owned(),
            "    }".to_owned(),
        ]);
    }
    lines.push("}".to_owned());
    lines
}

/// The property of a field, as the struct and a read see it (P2R-401, P2R-404).
fn field_signature(field: &Field) -> ParameterSignature {
    let ty = match field.kind {
        Kind::Int => RustType::I64,
        Kind::Bool => RustType::Bool,
        // A date is the stored text, which a read parses (P2R-405).
        Kind::Text | Kind::Untyped | Kind::Date => RustType::String,
    };
    let ty = if field.nullable {
        RustType::Option(Box::new(ty))
    } else {
        ty
    };
    ParameterSignature {
        php_name: field.column.clone().into_bytes(),
        rust_name: field.rust_name.clone(),
        snake: field.rust_name.trim_start_matches("r#").to_owned(),
        ty,
        mode: Mode::Shared,
        default: None,
    }
}

/// Eloquent's model class, lowercase.
const MODEL: &[u8] = b"illuminate\\database\\eloquent\\model";

/// The traits a model may use, lowercase (P2R-401).
const MODEL_TRAITS: [&[u8]; 2] = [
    b"illuminate\\database\\eloquent\\factories\\hasfactory",
    b"illuminate\\database\\eloquent\\softdeletes",
];

/// The properties a model may declare, which configure Eloquent (P2R-401).
const MODEL_PROPERTIES: [&[u8]; 5] = [b"$table", b"$fillable", b"$guarded", b"$hidden", b"$casts"];

/// A model of the input: its lowercase name, and the fields of its struct, or where the
/// problem points and why it has no struct (P2R-401).
pub(super) struct Model {
    pub(super) key: Vec<u8>,
    /// The fully qualified PHP name as declared, which Laravel's messages name (P2R-421).
    pub(super) name: String,
    pub(super) fields: Result<Vec<Field>, (Span, String)>,
    /// What the store of the model needs, or why its forms stop (P2R-410).
    pub(super) store: Result<StoreRules, String>,
    /// The lowercase names of the classes its `#[ObservedBy]` names (P2R-460).
    pub(super) observers: Vec<Vec<u8>>,
    /// True when its `booted()` empties the response cache after a write, so a converted
    /// write stops (P2R-463).
    pub(super) clears_cache: bool,
    /// The lowercase names of its finders, which convert into its `impl` (P2R-473).
    pub(super) finders: Vec<Vec<u8>>,
    /// Each relation method, and `getRouteKeyName`, by its lowercase name: left out of the
    /// output, or why it stops (P2R-470, P2R-472, P2R-480, P2R-482).
    pub(super) relations: HashMap<Vec<u8>, Result<(), String>>,
    /// Each relation method `return $this->hasMany(<C>::class);`, by its lowercase name,
    /// with the resolved lowercase name of `<C>` (P2R-718).
    pub(super) has_many: HashMap<Vec<u8>, Vec<u8>>,
    /// Each relation method of P2R-786 by its lowercase name.
    pub(super) belongs_to_many: HashMap<Vec<u8>, Attached>,
    /// The gap before each configuration property that P2R-401 reads, which holds its
    /// docblock (P2R-490).
    pub(super) configuration: Vec<Span>,
}

/// A field of a model's struct (P2R-401).
#[derive(Clone, Debug)]
pub(super) struct Field {
    pub(super) column: String,
    pub(super) rust_name: String,
    pub(super) kind: Kind,
    pub(super) nullable: bool,
    /// An index starts with the column (P2R-793).
    pub(super) indexed: bool,
}

/// Finds the models of the input, folds the migrations for their tables, and tells Mago the
/// type of each field (P2R-400 to P2R-403). It runs before Mago populates the codebase.
pub(super) fn find(
    units: &[(&[Statement<'_>], &ResolvedNames<'_>)],
    codebase: &mut CodebaseMetadata,
    migrations: Option<&[Migration]>,
    included: &HashSet<FileId>,
    version: PHPVersion,
) -> Vec<Model> {
    // A Model the input declares makes no class a model.
    let parent_included = codebase
        .get_class_like(MODEL)
        .is_some_and(|parent| included.contains(&parent.span.file_id));
    if !parent_included {
        return Vec::new();
    }
    let mut candidates: Vec<(Vec<u8>, &Class<'_>, &ResolvedNames<'_>)> = Vec::new();
    for (statements, names) in units {
        for statement in statements.iter() {
            let Statement::Class(class) = statement else {
                continue;
            };
            let Some(extends) = &class.extends else {
                continue;
            };
            let [parent] = extends.types.as_slice() else {
                continue;
            };
            if resolved(names, parent, parent.value()) == MODEL {
                let key = resolved(names, &class.name, class.name.value);
                candidates.push((key, class, *names));
            }
        }
    }
    let keyed: HashMap<Vec<u8>, String> = candidates
        .iter()
        .filter(|(_, class, names)| int_key(class, names))
        .map(|(key, class, _)| {
            (
                key.clone(),
                String::from_utf8_lossy(class.name.value).into_owned(),
            )
        })
        .collect();
    let folded = migrations.map(|migrations| fold(migrations, &keyed));
    let tables = folded.as_ref().map(|(tables, _)| tables);
    let public = public_properties(codebase);
    let observed_included = codebase
        .get_class_like(OBSERVED_BY)
        .is_some_and(|attribute| included.contains(&attribute.span.file_id));
    let mut models: Vec<Model> = candidates
        .iter()
        .map(|(key, class, names)| {
            // Laravel throws when it boots a model whose observer class does not exist.
            let observers = match class.attribute_lists.first() {
                None => Ok(Vec::new()),
                Some(first) if !observed_included => Err(first.span()),
                Some(_) => observed_by(class, names).and_then(|groups| {
                    let loads = |name: &Vec<u8>| {
                        codebase.class_exists(name)
                            && declared_tree(codebase, name, &mut HashSet::new())
                    };
                    match groups.iter().find(|(_, names)| !names.iter().all(loads)) {
                        Some((span, _)) => Err(*span),
                        None => Ok(groups.into_iter().flat_map(|(_, names)| names).collect()),
                    }
                }),
            };
            let refused = observers.as_ref().err().copied();
            let overridden = model_methods(codebase, class, names);
            let members = model_members(class, names, &overridden);
            let lookup = tables.map(|tables| tables.get(&members.table));
            let dated = carbon_tags(codebase, key);
            let (fields, store) =
                match model_fields(class, &members, (lookup, &dated), &public, refused) {
                    Ok((fields, store)) => (Ok(fields), store),
                    Err(reason) => (Err(reason), Err(String::new())),
                };
            let full = names
                .resolve(&class.name.span().start)
                .unwrap_or(class.name.value);
            Model {
                key: key.clone(),
                name: String::from_utf8_lossy(full.strip_prefix(b"\\").unwrap_or(full))
                    .into_owned(),
                fields,
                store,
                observers: observers.unwrap_or_default(),
                clears_cache: members.clears_cache,
                finders: members.finders.clone(),
                relations: {
                    let mut relations =
                        relation_methods(&members, names, codebase, included, lookup);
                    // Left out of the output with the relations (P2R-463); a finder is
                    // printed with the model instead (P2R-473).
                    if members.clears_cache {
                        relations.insert(b"booted".to_vec(), Ok(()));
                    }
                    for finder in &members.finders {
                        relations.insert(finder.clone(), Ok(()));
                    }
                    // A local scope is left out of the output (P2R-474).
                    for scope in &members.scopes {
                        relations.insert(scope.clone(), Ok(()));
                    }
                    relations
                },
                has_many: has_many(&members, names),
                belongs_to_many: belongs_to_many(&members, names),
                configuration: members.configuration,
            }
        })
        .collect();
    // The columns of each relation's pivot table, which a chain through the relation must
    // not name bare, because Laravel's join would then name it ambiguously (P2R-799).
    let names_of: HashMap<Vec<u8>, String> = models
        .iter()
        .map(|model| (model.key.clone(), model.name.clone()))
        .collect();
    for model in models.iter_mut() {
        let parent = foreign_key(&model.name);
        for attached in model.belongs_to_many.values_mut() {
            let Some(related) = names_of.get(&attached.related) else {
                continue;
            };
            let mut segments = [
                parent.trim_end_matches("_id").to_owned(),
                foreign_key(related).trim_end_matches("_id").to_owned(),
            ];
            segments.sort();
            if let Some(Table::Known(columns)) = tables.and_then(|t| t.get(&segments.join("_"))) {
                attached.pivot_columns =
                    Some(columns.iter().map(|column| column.name.clone()).collect());
            }
        }
    }
    // Two models of one table would keep two lists of its rows (P2R-410).
    let tables_of: Vec<Option<String>> = models
        .iter()
        .map(|model| model.store.as_ref().ok().map(|store| store.table.clone()))
        .collect();
    for (at, model) in models.iter_mut().enumerate() {
        let Some(table) = &tables_of[at] else {
            continue;
        };
        if tables_of
            .iter()
            .enumerate()
            .any(|(other, name)| other != at && name.as_ref() == Some(table))
        {
            model.store = Err(format!(
                "another model with a struct reads the table {table} too, and one store per model would split its rows (P2R-410)"
            ));
        } else if let Some((_, seeds)) = &folded {
            if seeds.tables.contains(&table.to_ascii_lowercase()) {
                model.store = Err(format!(
                    "a migration writes rows into the table {table}, which the store, empty when it starts, does not hold (P2R-410)"
                ));
            } else if seeds.any {
                model.store = Err(
                    "a migration writes rows through a table name the tool cannot read, which may be this model's table (P2R-410)"
                        .to_owned(),
                );
            }
        }
    }
    for model in &models {
        if let Ok(fields) = &model.fields {
            tell(codebase, &model.key, fields);
        }
    }
    tell_attached(codebase, &models);
    if !models.is_empty() {
        tell_static_forms(codebase, version);
        tell_when(codebase, included, version);
    }
    models
}

/// Laravel's `when()` returns `$this|TWhenReturnType`, which a callback without a return
/// value leaves without a type, so Mago types the chain as mixed. A patch of the vendored
/// trait keeps its parameters and template and returns `$this`, as `when()` does for the
/// callbacks a store chain takes (P2R-450).
fn tell_when(codebase: &mut CodebaseMetadata, included: &HashSet<FileId>, version: PHPVersion) {
    let vendored = codebase
        .get_class_like(CONDITIONABLE)
        .is_some_and(|conditionable| {
            included.contains(&conditionable.span.file_id)
                && conditionable
                    .methods
                    .iter()
                    .any(|method| method.as_bytes().eq_ignore_ascii_case(b"when"))
        });
    if !vendored {
        return;
    }
    let source = "<?php\n\nnamespace Illuminate\\Support\\Traits;\n\ntrait Conditionable\n{\n    /**\n     * @template TWhenParameter\n     * @param  (\\Closure($this): TWhenParameter)|TWhenParameter|null  $value\n     * @param  (callable($this, TWhenParameter): mixed)|null  $callback\n     * @param  (callable($this, TWhenParameter): mixed)|null  $default\n     * @return $this\n     */\n    public function when($value = null, ?callable $callback = null, ?callable $default = null)\n    {\n    }\n}\n";
    let file = File::new(
        Cow::Borrowed(b"php2rust://conditionable-patch.php"),
        FileType::Patch,
        None,
        Cow::Borrowed(source.as_bytes()),
    );
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    let names = NameResolver::new(&arena).resolve(program);
    let mut patch = scan_program(&arena, &file, program, &names, version);
    patch.convert_partial_to_patch();
    codebase.extend(patch);
    codebase.apply_patches_pass();
}

/// Laravel's attribute that names a model's observers, lowercase.
const OBSERVED_BY: &[u8] = b"illuminate\\database\\eloquent\\attributes\\observedby";

/// The span of each attribute group of a model with the lowercase names of the classes its
/// `#[ObservedBy]` attributes name as observers, or the span of the first group that holds
/// an attribute other than an `#[ObservedBy]` of one positional `X::class` or `[..]` of them
/// (P2R-460).
#[allow(clippy::type_complexity)]
fn observed_by(
    class: &Class<'_>,
    names: &ResolvedNames<'_>,
) -> Result<Vec<(Span, Vec<Vec<u8>>)>, Span> {
    let mut groups = Vec::new();
    for list in class.attribute_lists.iter() {
        let observers = list_observers(list, names).ok_or(list.span())?;
        groups.push((list.span(), observers));
    }
    Ok(groups)
}

/// The observers that one attribute group names, or `None` when it holds another attribute
/// or form (P2R-460).
fn list_observers(list: &AttributeList<'_>, names: &ResolvedNames<'_>) -> Option<Vec<Vec<u8>>> {
    let named = |expression: &Expression<'_>| match expression {
        Expression::Access(Access::ClassConstant(access))
            if matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                if constant.value.eq_ignore_ascii_case(b"class")) =>
        {
            match access.class {
                Expression::Identifier(identifier) => {
                    Some(resolved(names, identifier, identifier.value()))
                }
                _ => None,
            }
        }
        _ => None,
    };
    let mut observers = Vec::new();
    for attribute in list.attributes.iter() {
        if resolved(names, &attribute.name, attribute.name.value()) != OBSERVED_BY {
            return None;
        }
        let list = attribute.argument_list.as_ref()?;
        let [PartialArgument::Positional(argument)] = list.arguments.as_slice() else {
            return None;
        };
        if argument.ellipsis.is_some() {
            return None;
        }
        match argument.value {
            Expression::Array(array) if !array.elements.is_empty() => {
                for element in array.elements.iter() {
                    let ArrayElement::Value(element) = element else {
                        return None;
                    };
                    observers.push(named(element.value)?);
                }
            }
            value => observers.push(named(value)?),
        }
    }
    Some(observers)
}

/// True when the input or an included file declares the class-like `name` and its parents,
/// interfaces and traits at any depth, which PHP loads when Laravel boots a model it
/// observes; Mago reports a missing one only in the input. A built-in one stops too, because
/// Mago's stubs also name classes of extensions that PHP may not load (P2R-460).
fn declared_tree(codebase: &CodebaseMetadata, name: &[u8], seen: &mut HashSet<Vec<u8>>) -> bool {
    if !seen.insert(name.to_ascii_lowercase()) {
        return true;
    }
    let Some(class) = codebase.get_class_like(name) else {
        return false;
    };
    if class.flags.is_built_in() {
        return false;
    }
    class
        .direct_parent_class
        .iter()
        .chain(class.direct_parent_interfaces.iter())
        .chain(class.used_traits.iter())
        .all(|parent| declared_tree(codebase, parent.as_bytes(), seen))
}

/// Laravel's trait that gives the query builder `when()`, lowercase.
pub(super) const CONDITIONABLE: &[u8] = b"illuminate\\support\\traits\\conditionable";

/// The lowercase fully qualified name of the name at `node`, written `raw`.
pub(super) fn resolved(names: &ResolvedNames<'_>, node: &impl HasSpan, raw: &[u8]) -> Vec<u8> {
    let full = names.resolve(&node.span().start).unwrap_or(raw);
    full.strip_prefix(b"\\")
        .unwrap_or(full)
        .to_ascii_lowercase()
}

/// True when the model keeps Laravel's int key, which `foreignIdFor` reads (P2R-400).
fn int_key(class: &Class<'_>, names: &ResolvedNames<'_>) -> bool {
    class.members.iter().all(|member| match member {
        ClassLikeMember::Property(Property::Plain(plain)) => plain.items.iter().all(|item| {
            ![&b"$primaryKey"[..], b"$keyType", b"$incrementing"].contains(&item.variable().name)
        }),
        ClassLikeMember::Method(method) => ![&b"getkeyname"[..], b"getkeytype", b"getforeignkey"]
            .contains(&method.name.value.to_ascii_lowercase().as_slice()),
        ClassLikeMember::TraitUse(trait_use) => trait_use
            .trait_names
            .iter()
            .all(|name| MODEL_TRAITS.contains(&resolved(names, name, name.value()).as_slice())),
        _ => true,
    })
}

/// The names, without `$`, of the public instance properties of Eloquent's model and its
/// traits, which PHP reads before `__get` (P2R-401).
fn public_properties(codebase: &CodebaseMetadata) -> HashSet<String> {
    with_traits(codebase, vec![MODEL.to_vec()])
        .into_iter()
        .flat_map(|class| class.properties.values())
        .filter(|property| {
            property.read_visibility == Visibility::Public && !property.flags.is_static()
        })
        .map(|property| {
            let text = String::from_utf8_lossy(property.name.0.as_bytes());
            text.trim_start_matches('$').to_owned()
        })
        .collect()
}

/// The columns that the model `key`'s own `@property` tags type as Laravel's `Carbon`, with
/// or without null: a date that Mago types for each read, so the struct keeps it (P2R-405).
fn carbon_tags(codebase: &CodebaseMetadata, key: &[u8]) -> HashSet<String> {
    // Before Mago populates the codebase, a tag's class is a reference by name.
    let named = |name: &[u8]| {
        name.eq_ignore_ascii_case(b"illuminate\\support\\carbon")
            || name.eq_ignore_ascii_case(b"carbon\\carbon")
    };
    let carbon =
        |union: &ttype::union::TUnion| {
            let is_carbon = |atomic: &ttype::atomic::TAtomic| match atomic {
                ttype::atomic::TAtomic::Reference(
                    ttype::atomic::reference::TReference::Symbol { name, .. },
                ) => named(name.as_bytes()),
                ttype::atomic::TAtomic::Object(ttype::atomic::object::TObject::Named(found)) => {
                    named(found.name.as_bytes())
                }
                _ => false,
            };
            union.types.iter().any(is_carbon)
                && union.types.iter().all(|atomic| {
                    matches!(atomic, ttype::atomic::TAtomic::Null) || is_carbon(atomic)
                })
        };
    codebase
        .get_class_like(key)
        .map(|class| {
            class
                .magic_properties
                .iter()
                .filter(|(_, property)| {
                    property
                        .type_metadata
                        .as_ref()
                        .is_some_and(|declared| carbon(&declared.type_union))
                })
                .map(|(name, _)| {
                    String::from_utf8_lossy(name.as_bytes())
                        .trim_start_matches('$')
                        .to_owned()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The class-likes that the lowercase names `pending` name and their traits at any depth,
/// each once. `find` runs before Mago populates the codebase, which is when Mago adds the
/// traits of traits to `used_traits`, so this walks them itself (P2R-401).
fn with_traits(codebase: &CodebaseMetadata, mut pending: Vec<Vec<u8>>) -> Vec<&ClassLikeMetadata> {
    let mut found = Vec::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(class) = codebase.get_class_like(&name) else {
            continue;
        };
        pending.extend(
            class
                .used_traits
                .iter()
                .map(|used| used.as_bytes().to_ascii_lowercase()),
        );
        found.push(class);
    }
    found
}

/// The fields of a model, or where and why it has no struct (P2R-401, P2R-402). `lookup`
/// is `None` without migrations, or what they say of the model's table.
fn model_fields(
    class: &Class<'_>,
    members: &ModelMembers<'_, '_>,
    (lookup, dated): (Option<Option<&Table>>, &HashSet<String>),
    public: &HashSet<String>,
    refused: Option<Span>,
) -> Result<FieldsAndStore, (Span, String)> {
    // The attribute group that takes the struct away (P2R-401, P2R-460).
    if let Some(span) = refused {
        return Err((
            span,
            "an attribute on a model is supported only as Laravel's #[ObservedBy(X::class)] or #[ObservedBy([X::class, ..])] naming classes (not interfaces, traits or enums) that the input or an included file declares with their parents, interfaces and traits, none built into PHP, because another attribute may change what an attribute read gives and Laravel throws when it cannot load an observer, so the model takes no struct (P2R-401, P2R-460)".to_owned(),
        ));
    }
    if let Some(modifier) = class
        .modifiers
        .iter()
        .find(|m| !matches!(m, Modifier::Final(_)))
    {
        return Err((
            modifier.span(),
            "a model may be final, and no other modifier is supported (P2R-401)".to_owned(),
        ));
    }
    if let Some(implements) = &class.implements {
        return Err((
            implements.span(),
            "a model that implements an interface is not supported (P2R-401)".to_owned(),
        ));
    }
    if let Some(span) = members.other {
        return Err((
            span,
            "PHP may read an attribute of a model through this member (an accessor, an override of a method of Model or of a trait the model uses, another property, constant or trait), so the model takes no struct (P2R-401)".to_owned(),
        ));
    }
    let (table, casts) = (&members.table, &members.casts);
    let (timestamps, soft_deletes) = (members.timestamps, members.soft_deletes);
    let Some(lookup) = lookup else {
        return Err((
            class.name.span(),
            "a model needs --migrations, which declare the columns of its table (P2R-401)"
                .to_owned(),
        ));
    };
    let columns = match lookup {
        Some(Table::Known(columns)) => columns,
        Some(Table::Unknown(reason)) => {
            return Err((
                class.name.span(),
                format!(
                    "the migrations leave the table {table} of this model unknown: {reason} (P2R-400)"
                ),
            ));
        }
        None => {
            return Err((
                class.name.span(),
                format!("no migration creates the table {table} of this model (P2R-401)"),
            ));
        }
    };
    let mut cast_names: Vec<&String> = casts.keys().collect();
    cast_names.sort();
    if let Some(missing) = cast_names
        .iter()
        .find(|name| !columns.iter().any(|column| &&column.name == *name))
    {
        return Err((
            class.name.span(),
            format!(
                "a cast names the column {missing}, which the table {table} does not have (P2R-401)"
            ),
        ));
    }
    let mut fields: Vec<Field> = Vec::new();
    for column in columns {
        let kind = match casts.get(&column.name) {
            // A date cast keeps the column where the model's own tag types it as Carbon
            // (P2R-405).
            Some(Some(Kind::Date)) if !dated.contains(&column.name) => continue,
            Some(Some(kind)) => *kind,
            Some(None) => continue,
            // Laravel casts the key `id` to int under the model's casts, as its key type is
            // int and it increments (a model that changes either takes no struct).
            None if column.name == "id" => Kind::Int,
            // And it reads these as dates, whatever the column method: the struct keeps a
            // timestamp where the model's own tag types it as Carbon (P2R-405).
            None if timestamps
                && (column.name == "created_at" || column.name == "updated_at")
                && dated.contains(&column.name) =>
            {
                Kind::Date
            }
            None if (timestamps
                && (column.name == "created_at" || column.name == "updated_at"))
                || (soft_deletes && column.name == "deleted_at") =>
            {
                continue;
            }
            None if column.kind == Kind::Untyped => continue,
            None => column.kind,
        };
        // PHP reads a public property of the model instead of the column.
        if public.contains(&column.name) {
            continue;
        }
        let Some(rust_name) = names::rust_name(&column.name) else {
            continue;
        };
        if let Some(other) = fields.iter().find(|field| field.rust_name == rust_name) {
            return Err((
                class.name.span(),
                format!(
                    "the columns {} and {} give the same Rust name {rust_name} (P2R-131)",
                    other.column, column.name
                ),
            ));
        }
        fields.push(Field {
            column: column.name.clone(),
            rust_name,
            kind,
            nullable: column.nullable,
            indexed: column.indexed,
        });
    }
    let store = store_rules(
        class,
        table,
        columns,
        &fields,
        casts,
        (timestamps, soft_deletes),
    );
    Ok((fields, store))
}

/// The fields of a model's struct, and what its store needs or why its forms stop.
type FieldsAndStore = (Vec<Field>, Result<StoreRules, String>);

/// What the store of a model needs, or why each form stops on the model (P2R-410).
#[derive(Clone, Debug)]
pub(super) struct StoreRules {
    pub(super) table: String,
    /// The fields whose values SQLite stores by the column's type, so a value reads back as
    /// another value, each with the reason: a `String` field of a column that is not text
    /// (`'1.0'` as `'1'`) and an `i64` field of a REAL column (2^53 + 1 as 2^53).
    pub(super) retyped: HashMap<String, &'static str>,
    pub(super) create: Result<CreateRules, String>,
    /// True for a model that uses `SoftDeletes`, which a route does not bind (P2R-714).
    pub(super) soft_deletes: bool,
    /// True while the model keeps `created_at` and `updated_at`, which `create` writes.
    pub(super) timestamps: bool,
}

/// What `create` needs of a model (P2R-411).
#[derive(Clone, Debug)]
pub(super) struct CreateRules {
    /// The keys `create` may name, or `None` for every key (`$guarded = []`).
    pub(super) fillable: Option<HashSet<String>>,
    /// The columns whose default the database stores when an insert does not name them.
    pub(super) defaults: HashSet<String>,
}

fn store_rules(
    class: &Class<'_>,
    table: &str,
    columns: &[Column],
    fields: &[Field],
    casts: &HashMap<String, Option<Kind>>,
    (timestamps, soft_deletes): (bool, bool),
) -> Result<StoreRules, String> {
    // Laravel's queries of a SoftDeletes model skip a row whose deleted_at is set, which the
    // store, holding no such column, never has; a field or a default of it could set one.
    if soft_deletes
        && (!columns.iter().any(|c| c.name == "deleted_at" && !c.default)
            || fields.iter().any(|f| f.column == "deleted_at"))
    {
        return Err(format!(
            "the model uses SoftDeletes, so Laravel's queries read deleted_at, which the table {table} needs as a column without a default that the struct leaves out (P2R-410)"
        ));
    }
    // The store numbers the rows as `id()`, an auto-increment key, does.
    let numbered = columns.iter().any(|c| c.name == "id" && c.increments)
        && !casts.contains_key("id")
        && fields
            .iter()
            .any(|f| f.column == "id" && f.kind == Kind::Int && !f.nullable);
    if !numbered {
        return Err(format!(
            "the store needs a field id of type int whose column id() declares and no cast changes, and the model of the table {table} has none (P2R-410)"
        ));
    }
    let retyped = fields
        .iter()
        .filter_map(|f| {
            let column = columns.iter().find(|c| c.name == f.column)?;
            let reason = match f.kind {
                Kind::Text if column.kind != Kind::Text => NUMERIC_TEXT,
                Kind::Int if column.real => REAL_INT,
                _ => return None,
            };
            Some((f.column.clone(), reason))
        })
        .collect();
    Ok(StoreRules {
        table: table.to_owned(),
        retyped,
        create: create_rules(class, table, columns, fields, timestamps),
        soft_deletes,
        timestamps,
    })
}

fn create_rules(
    class: &Class<'_>,
    table: &str,
    columns: &[Column],
    fields: &[Field],
    timestamps: bool,
) -> Result<CreateRules, String> {
    let field = |name: &str| fields.iter().any(|field| field.column == name);
    // Laravel writes both timestamps on every create while the model keeps them, also into
    // a field the struct keeps (P2R-405, P2R-411).
    if timestamps {
        let both = ["created_at", "updated_at"]
            .iter()
            .all(|name| columns.iter().any(|c| c.name == *name));
        if !both {
            return Err(format!(
                "Laravel writes created_at and updated_at on create, so the table {table} needs both, or the model $timestamps = false (P2R-411)"
            ));
        }
    }
    let needed = columns.iter().find(|c| {
        !c.nullable
            && !c.default
            && c.name != "id"
            && !(timestamps && (c.name == "created_at" || c.name == "updated_at"))
            && !field(&c.name)
    });
    if let Some(column) = needed {
        return Err(format!(
            "the column {} of the table {table} cannot be null, has no default and is left out of the struct, so create cannot give it a value (P2R-411)",
            column.name
        ));
    }
    Ok(CreateRules {
        fillable: fillable_keys(class)?,
        defaults: columns
            .iter()
            .filter(|c| c.default)
            .map(|c| c.name.clone())
            .collect(),
    })
}

/// The keys of `$fillable`, or `None` when `$guarded = []` makes every key fillable;
/// any other declaration stops `create` (P2R-411).
fn fillable_keys(class: &Class<'_>) -> Result<Option<HashSet<String>>, String> {
    let mut fillable: Option<HashSet<String>> = None;
    let mut open = false;
    for member in class.members.iter() {
        let ClassLikeMember::Property(Property::Plain(plain)) = member else {
            continue;
        };
        let [PropertyItem::Concrete(item)] = plain.items.as_slice() else {
            continue;
        };
        let array = match item.value {
            Expression::Array(array) => Some(array),
            _ => None,
        };
        match item.variable.name {
            b"$fillable" => {
                let keys = array
                    .and_then(|array| {
                        array
                            .elements
                            .iter()
                            .map(|element| match element {
                                ArrayElement::Value(value) => string_literal(value.value),
                                _ => None,
                            })
                            .collect::<Option<HashSet<String>>>()
                    })
                    .ok_or("the model's $fillable is not a list of string literals (P2R-411)")?;
                fillable = Some(keys);
            }
            b"$guarded" => open = array.is_some_and(|array| array.elements.is_empty()),
            _ => {}
        }
    }
    // Laravel looks in $fillable first, and with an empty one fills what $guarded allows.
    match (fillable, open) {
        (Some(keys), _) if !keys.is_empty() => Ok(Some(keys)),
        (_, true) => Ok(None),
        _ => Err(
            "the model declares neither $fillable with keys nor $guarded = [], so Laravel refuses the keys of create (P2R-411)"
                .to_owned(),
        ),
    }
}

/// What a member of a model is (P2R-401).
enum Member {
    /// `protected $table = '<t>';`
    Table(String),
    /// `protected $casts = [..];` and the method `casts()`, each column with the kind of
    /// its cast, or none for a cast that leaves the column out.
    Casts(HashMap<String, Option<Kind>>),
    CastsMethod(HashMap<String, Option<Kind>>),
    /// Another property or trait use that configures Eloquent.
    LeftOut,
    /// A relation (P2R-470), `getRouteKeyName` or a scope, which change no read.
    KeepsReads,
    /// A `booted()` that only empties the response cache after writes (P2R-463).
    ClearsCache,
    /// A `public static` finder that returns the model or null (P2R-473).
    Finder,
    /// A local scope, left out of the output (P2R-474).
    Scope,
    Other,
}

/// True for a finder of P2R-473: `public static`, without attributes or `&`, a name
/// without `__`, the return type `?self` or `?<the model>`, and one `return`.
fn finder_form(method: &Method<'_>, names: &ResolvedNames<'_>, model: &[u8]) -> bool {
    let form = MemberForm::of_method(method, names);
    let kinds: Vec<ModifierKind> = form
        .modifiers
        .iter()
        .map(|modifier| modifier.kind)
        .collect();
    let returns_self = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
        Some(Hint::Nullable(nullable)) => match nullable.hint {
            Hint::Self_(_) => true,
            Hint::Identifier(identifier) => {
                resolved(names, identifier, identifier.value()) == model
            }
            _ => false,
        },
        _ => false,
    };
    let MethodBody::Concrete(block) = &method.body else {
        return false;
    };
    kinds.len() == 2
        && kinds.contains(&ModifierKind::Public)
        && kinds.contains(&ModifierKind::Static)
        && form.attribute_groups.is_empty()
        && !form.by_reference
        && !form.name.starts_with(b"__")
        && returns_self
        && matches!(
            block.statements.as_slice(),
            [Statement::Return(Return { value: Some(_), .. })]
        )
}

/// The links of a local scope of P2R-474, joined by `->` and written from the syntax, which
/// replace a call of the scope in a lowered controller; `None` outside the form.
pub(crate) fn scope_links(method: &Method<'_>, names: &ResolvedNames<'_>) -> Option<String> {
    const BUILDER: &[u8] = b"illuminate\\database\\eloquent\\builder";
    let builder = |hint: &Hint<'_>| {
        matches!(hint, Hint::Identifier(identifier)
            if resolved(names, identifier, identifier.value()) == BUILDER)
    };
    let form = MemberForm::of_method(method, names);
    let public = matches!(form.modifiers.as_slice(), [only] if only.kind == ModifierKind::Public);
    if form.name.len() <= b"scope".len()
        || !form.name.starts_with(b"scope")
        || !public
        || !form.attribute_groups.is_empty()
        || form.by_reference
        || !method
            .return_type_hint
            .as_ref()
            .is_some_and(|hint| builder(&hint.hint))
    {
        return None;
    }
    let [parameter] = method.parameter_list.parameters.as_slice() else {
        return None;
    };
    let shape = ParameterForm::of(parameter);
    if shape.default != DefaultValue::None
        || shape.ampersand.is_some()
        || shape.ellipsis.is_some()
        || !shape.modifiers.is_empty()
        || shape.hooks
        || !shape.attribute_groups.is_empty()
        || !parameter.hint.as_ref().is_some_and(builder)
    {
        return None;
    }
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    let [
        Statement::Return(Return {
            value: Some(value), ..
        }),
    ] = block.statements.as_slice()
    else {
        return None;
    };
    let mut links = Vec::new();
    let mut at = *value;
    loop {
        match at {
            Expression::Call(Call::Method(call)) => {
                links.push(scope_link(call)?);
                at = call.object;
            }
            Expression::Variable(Variable::Direct(variable))
                if variable.name == parameter.variable.name && !links.is_empty() =>
            {
                break;
            }
            _ => return None,
        }
    }
    links.reverse();
    Some(links.join("->"))
}

/// One link of a scope of P2R-474, as written: `where` of a column and a value, or of a
/// column, an operator and a value, `whereNull` or `whereNotNull` of a column.
fn scope_link(call: &MethodCall<'_>) -> Option<String> {
    let ClassLikeMemberSelector::Identifier(name) = &call.method else {
        return None;
    };
    let mut arguments = Vec::new();
    for argument in call.argument_list.arguments.iter() {
        let Argument::Positional(argument) = argument else {
            return None;
        };
        if argument.ellipsis.is_some() {
            return None;
        }
        arguments.push(&argument.value);
    }
    let column = |expression: &Expression<'_>| match expression {
        Expression::Literal(Literal::String(string)) if plain_string(string) => {
            Some(String::from_utf8_lossy(string.raw).into_owned())
        }
        _ => None,
    };
    let value = |expression: &Expression<'_>| match expression {
        Expression::Literal(Literal::Integer(integer)) => {
            Some(String::from_utf8_lossy(integer.raw).into_owned())
        }
        Expression::Literal(Literal::True(_)) => Some("true".to_owned()),
        Expression::Literal(Literal::False(_)) => Some("false".to_owned()),
        Expression::Call(Call::Function(call))
            if call.argument_list.arguments.is_empty()
                && matches!(call.function, Expression::Identifier(Identifier::Local(local))
                    if local.value == b"now") =>
        {
            Some("now()".to_owned())
        }
        other => column(other),
    };
    const OPERATORS: [&str; 7] = ["'='", "'<'", "'>'", "'<='", "'>='", "'!='", "'<>'"];
    let written = match (name.value, arguments.as_slice()) {
        (b"where", [first, second]) => vec![column(first)?, value(second)?],
        (b"where", [first, operator, third]) => {
            let operator = column(operator).filter(|op| OPERATORS.contains(&op.as_str()))?;
            vec![column(first)?, operator, value(third)?]
        }
        (b"whereNull" | b"whereNotNull", [first]) => vec![column(first)?],
        _ => return None,
    };
    Some(format!(
        "{}({})",
        String::from_utf8_lossy(name.value),
        written.join(", ")
    ))
}

/// The model events after a write, whose hooks P2R-463 admits, lowercase.
const WRITTEN_EVENTS: [&[u8]; 6] = [
    b"created",
    b"updated",
    b"saved",
    b"deleted",
    b"restored",
    b"forcedeleted",
];

/// True for `protected static function booted(): void` whose body is only statements
/// `static::<event>(static fn() => ResponseCache::clear());` (P2R-463).
fn clears_cache_only(method: &Method<'_>, names: &ResolvedNames<'_>) -> bool {
    let form = MemberForm::of_method(method, names);
    let kinds: Vec<ModifierKind> = form
        .modifiers
        .iter()
        .map(|modifier| modifier.kind)
        .collect();
    let signature = form.name == b"booted"
        && kinds.len() == 2
        && kinds.contains(&ModifierKind::Protected)
        && kinds.contains(&ModifierKind::Static)
        && form.attribute_groups.is_empty()
        && form.parameters == 0
        && !form.by_reference
        && matches!(
            method.return_type_hint.as_ref().map(|hint| &hint.hint),
            Some(Hint::Void(_))
        );
    let MethodBody::Concrete(block) = &method.body else {
        return false;
    };
    signature
        && !block.statements.is_empty()
        && block.statements.iter().all(|statement| {
            let Statement::Expression(ExpressionStatement { expression, .. }) = statement else {
                return false;
            };
            let Expression::Call(Call::StaticMethod(hook)) = expression else {
                return false;
            };
            let event = match &hook.method {
                ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
                _ => return false,
            };
            let [Argument::Positional(argument)] = hook.argument_list.arguments.as_slice() else {
                return false;
            };
            let Expression::ArrowFunction(arrow) = argument.value else {
                return false;
            };
            let Expression::Call(Call::StaticMethod(clear)) = arrow.expression else {
                return false;
            };
            matches!(hook.class, Expression::Static(_))
                && WRITTEN_EVENTS.contains(&event.as_slice())
                && arrow.r#static.is_some()
                && arrow.ampersand.is_none()
                && arrow.attribute_lists.is_empty()
                && arrow.parameter_list.parameters.is_empty()
                && arrow.return_type_hint.is_none()
                && matches!(clear.class, Expression::Identifier(name)
                    if resolved(names, name, name.value()) == b"spatie\\responsecache\\facades\\responsecache")
                && matches!(&clear.method, ClassLikeMemberSelector::Identifier(name) if name.value == b"clear")
                && clear.argument_list.arguments.is_empty()
        })
}

fn model_member(
    member: &ClassLikeMember<'_>,
    names: &ResolvedNames<'_>,
    overridden: &HashSet<Vec<u8>>,
) -> Member {
    match member {
        ClassLikeMember::TraitUse(trait_use) => {
            let known = trait_use
                .trait_names
                .iter()
                .all(|name| MODEL_TRAITS.contains(&resolved(names, name, name.value()).as_slice()));
            if known && matches!(trait_use.specification, TraitUseSpecification::Abstract(_)) {
                Member::LeftOut
            } else {
                Member::Other
            }
        }
        ClassLikeMember::Property(property @ Property::Plain(plain)) => {
            let form = MemberForm::of_property(property, names);
            // `public $timestamps = false;` changes only the date columns, which have no field.
            if form.only(ModifierKind::Public)
                && plain.hint.is_none()
                && form.attribute_groups.is_empty()
                && matches!(plain.items.as_slice(), [PropertyItem::Concrete(item)]
                    if item.variable.name == b"$timestamps"
                        && matches!(item.value, Expression::Literal(Literal::True(_) | Literal::False(_))))
            {
                return Member::LeftOut;
            }
            let [PropertyItem::Concrete(item)] = plain.items.as_slice() else {
                return Member::Other;
            };
            if !form.only(ModifierKind::Protected)
                || plain.hint.is_some()
                || !form.attribute_groups.is_empty()
                || !MODEL_PROPERTIES.contains(&item.variable.name)
            {
                return Member::Other;
            }
            match item.variable.name {
                b"$table" => match string_literal(item.value) {
                    Some(table) => Member::Table(table),
                    None => Member::Other,
                },
                b"$casts" => match cast_map(item.value) {
                    Some(map) => Member::Casts(map),
                    None => Member::Other,
                },
                _ if plain_literal(item.value) => Member::LeftOut,
                _ => Member::Other,
            }
        }
        ClassLikeMember::Method(method) => {
            let form = MemberForm::of_method(method, names);
            let lower = &form.name;
            if lower == b"casts" {
                return match casts_method(method, names) {
                    Some(map) => Member::CastsMethod(map),
                    None => Member::Other,
                };
            }
            // Laravel reads an attribute through an accessor, a method returning
            // `Casts\Attribute`, or a method of the model that this one overrides; it runs a
            // method with `#[Boot]` or `#[Initialize]`, or named boot<Trait> or
            // initialize<Trait>, when it boots or builds the model.
            let accessor = lower.len() > b"getattribute".len()
                && (lower.starts_with(b"get") || lower.starts_with(b"set"))
                && lower.ends_with(b"attribute");
            let attribute = method
                .return_type_hint
                .as_ref()
                .is_some_and(|hint| names_attribute(&hint.hint, names));
            let lifecycle = lower.starts_with(b"boot") || lower.starts_with(b"initialize");
            let attributed = form.attributed_beyond_override();
            if lower == b"booted" && clears_cache_only(method, names) {
                Member::ClearsCache
            } else if lower == b"getroutekeyname" && !attributed {
                Member::KeepsReads
            } else if accessor || attribute || lifecycle || attributed || overridden.contains(lower)
            {
                Member::Other
            } else {
                Member::KeepsReads
            }
        }
        _ => Member::Other,
    }
}

/// True for a type that names `Casts\Attribute`, also inside `?` or a union, which Laravel
/// reads as an accessor (P2R-401).
fn names_attribute(hint: &Hint<'_>, names: &ResolvedNames<'_>) -> bool {
    match hint {
        Hint::Identifier(identifier) => {
            resolved(names, identifier, identifier.value())
                == b"illuminate\\database\\eloquent\\casts\\attribute"
        }
        Hint::Nullable(nullable) => names_attribute(nullable.hint, names),
        Hint::Union(union) => {
            names_attribute(union.left, names) || names_attribute(union.right, names)
        }
        Hint::Parenthesized(inner) => names_attribute(inner.hint, names),
        _ => false,
    }
}

/// What the members of a model class decide, from one walk over them (P2R-401).
struct ModelMembers<'c, 'a> {
    /// The last `$table` literal, or the name Laravel derives from the class name.
    table: String,
    /// `$casts` with `casts()` merged over it, each column with the kind of its cast.
    casts: HashMap<String, Option<Kind>>,
    /// False when the model declares `$timestamps = false`.
    timestamps: bool,
    /// True when the model uses Laravel's `SoftDeletes`.
    soft_deletes: bool,
    /// The first member that takes the struct away.
    other: Option<Span>,
    /// True when `booted()` only empties the response cache after writes (P2R-463).
    clears_cache: bool,
    /// The lowercase names of the finders of P2R-473.
    finders: Vec<Vec<u8>>,
    /// The lowercase names of the local scopes of P2R-474.
    scopes: Vec<Vec<u8>>,
    /// The gap before each configuration property that P2R-401 reads as a literal and
    /// leaves out, from the end of the member before it to its start, which holds its
    /// docblock (P2R-490).
    configuration: Vec<Span>,
    /// The methods that keep the struct, in source order, each with true for
    /// `getRouteKeyName` (P2R-470, P2R-480).
    kept: Vec<(&'c Method<'a>, bool)>,
}

/// Classifies each member of the model `class` once, by `model_member`, and gathers what
/// the struct, the configuration spans and the relation methods read (P2R-401, P2R-490).
fn model_members<'c, 'a>(
    class: &'c Class<'a>,
    names: &ResolvedNames<'_>,
    overridden: &HashSet<Vec<u8>>,
) -> ModelMembers<'c, 'a> {
    let mut table = None;
    let mut casts: HashMap<String, Option<Kind>> = HashMap::new();
    let mut later_casts: HashMap<String, Option<Kind>> = HashMap::new();
    let mut timestamps = true;
    let mut soft_deletes = false;
    let mut other = None;
    let mut clears_cache = false;
    let mut finders = Vec::new();
    let mut scopes = Vec::new();
    let model = resolved(names, &class.name, class.name.value);
    let method_name = |member: &ClassLikeMember<'_>| match member {
        ClassLikeMember::Method(method) => method.name.value.to_ascii_lowercase(),
        _ => Vec::new(),
    };
    let mut configuration = Vec::new();
    let mut kept = Vec::new();
    let mut before = class.left_brace;
    for member in class.members.iter() {
        let span = member.span();
        match member {
            ClassLikeMember::Property(Property::Plain(plain))
                if matches!(plain.items.as_slice(), [PropertyItem::Concrete(item)]
                    if item.variable.name == b"$timestamps"
                        && matches!(item.value, Expression::Literal(Literal::False(_)))) =>
            {
                timestamps = false;
            }
            ClassLikeMember::TraitUse(trait_use)
                if trait_use.trait_names.iter().any(|name| {
                    resolved(names, name, name.value())
                        == b"illuminate\\database\\eloquent\\softdeletes"
                }) =>
            {
                soft_deletes = true;
            }
            _ => {}
        }
        let kind = match member {
            ClassLikeMember::Method(method) if finder_form(method, names, &model) => Member::Finder,
            // A local scope, which a lowered controller inlines (P2R-474).
            ClassLikeMember::Method(method)
                if scope_links(method, names).is_some()
                    && !overridden.contains(&method.name.value.to_ascii_lowercase()) =>
            {
                Member::Scope
            }
            _ => model_member(member, names, overridden),
        };
        if matches!(member, ClassLikeMember::Property(_))
            && matches!(kind, Member::Table(_) | Member::Casts(_) | Member::LeftOut)
        {
            // Only the gap before the declaration: Mago puts the docblock finding there, and
            // the native-type variants, which PHP refuses, inside the declaration.
            configuration.push(Span::new(span.file_id, before.end, span.start));
        }
        match kind {
            Member::Table(name) => table = Some(name),
            Member::Casts(map) => casts.extend(map),
            Member::CastsMethod(map) => later_casts.extend(map),
            Member::LeftOut => {}
            Member::ClearsCache => clears_cache = true,
            Member::Finder => finders.push(method_name(member)),
            Member::Scope => scopes.push(method_name(member)),
            Member::KeepsReads => {
                if let ClassLikeMember::Method(method) = member {
                    let route_key = method.name.value.eq_ignore_ascii_case(b"getRouteKeyName");
                    kept.push((method, route_key));
                }
            }
            Member::Other => {
                other.get_or_insert(span);
            }
        }
        before = span;
    }
    // Laravel merges casts() over $casts.
    casts.extend(later_casts);
    ModelMembers {
        table: table.unwrap_or_else(|| table_name(&String::from_utf8_lossy(class.name.value))),
        casts,
        timestamps,
        soft_deletes,
        other,
        clears_cache,
        finders,
        scopes,
        configuration,
        kept,
    }
}

/// Laravel's namespace of relation classes, lowercase.
const RELATIONS: &[u8] = b"illuminate\\database\\eloquent\\relations\\";

/// The relation classes that P2R-470 admits, by lowercase short name, each with the helper
/// that builds it.
const RELATION_HELPERS: [(&[u8], &[u8]); 9] = [
    (b"belongsto", b"belongsTo"),
    (b"hasmany", b"hasMany"),
    (b"hasone", b"hasOne"),
    (b"belongstomany", b"belongsToMany"),
    (b"hasmanythrough", b"hasManyThrough"),
    (b"hasonethrough", b"hasOneThrough"),
    (b"morphto", b"morphTo"),
    (b"morphmany", b"morphMany"),
    (b"morphone", b"morphOne"),
];

/// Each relation method of a model, and `getRouteKeyName`, by its lowercase name: `Ok` when
/// P2R-470 or P2R-480 admits it, or why it stops. A method that P2R-401 treats otherwise, or
/// that is no relation method, is not in the map (P2R-470, P2R-472, P2R-480, P2R-482).
fn relation_methods(
    members: &ModelMembers<'_, '_>,
    names: &ResolvedNames<'_>,
    codebase: &CodebaseMetadata,
    included: &HashSet<FileId>,
    lookup: Option<Option<&Table>>,
) -> HashMap<Vec<u8>, Result<(), String>> {
    // A model whose table is unknown takes no struct and stops (P2R-401).
    let columns: &[Column] = match lookup {
        Some(Some(Table::Known(columns))) => columns,
        _ => &[],
    };
    let mut relations = HashMap::new();
    // P2R-401 takes the struct away for another kind of method, and its rule wins.
    for &(method, route_key) in &members.kept {
        let lower = method.name.value.to_ascii_lowercase();
        let relation = method
            .return_type_hint
            .as_ref()
            .is_some_and(|hint| names_relation(&hint.hint, names))
            || this_call(method).is_some();
        if route_key {
            relations
                .entry(lower)
                .or_insert_with(|| route_key_verdict(method, names, model_route_key(codebase)));
        } else if relation {
            relations
                .entry(lower)
                .or_insert_with(|| relation_verdict(method, names, codebase, included, columns));
        }
    }
    relations
}

/// The foreign key of a `hasMany` of the model of the PHP name `name`: Laravel's
/// `Str::snake` of its short name, then `_id` (P2R-718).
pub(super) fn foreign_key(name: &str) -> String {
    let short = name.rsplit('\\').next().unwrap_or_default();
    let mut key = String::new();
    for (at, letter) in short.chars().enumerate() {
        if at > 0 && letter.is_ascii_uppercase() {
            key.push('_');
        }
        key.push(letter.to_ascii_lowercase());
    }
    key.push_str("_id");
    key
}

/// Each kept method whose body is `return $this->hasMany(<C>::class);`, by its lowercase
/// name, with the resolved lowercase name of `<C>`; whether P2R-470 admits it is the
/// relations' verdict (P2R-718).
fn has_many(
    members: &ModelMembers<'_, '_>,
    names: &ResolvedNames<'_>,
) -> HashMap<Vec<u8>, Vec<u8>> {
    let mut found = HashMap::new();
    for &(method, _) in &members.kept {
        let Some((called, arguments, links)) = this_call(method) else {
            continue;
        };
        let class = match arguments.arguments.iter().collect::<Vec<_>>().as_slice() {
            [Argument::Positional(positional)] if positional.ellipsis.is_none() => {
                match positional.value {
                    Expression::Access(Access::ClassConstant(access))
                        if matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                            if constant.value.eq_ignore_ascii_case(b"class")) =>
                    {
                        match access.class {
                            Expression::Identifier(identifier) => {
                                Some(resolved(names, identifier, identifier.value()))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(class) = class.filter(|_| links.is_empty() && called == b"hasMany") {
            found.insert(
                method.name.value.to_ascii_lowercase(),
                class.to_ascii_lowercase(),
            );
        }
    }
    found
}

/// Each kept method whose body is `return $this->belongsToMany(<C>::class);`, or that with
/// `->withTimestamps()`, by its lowercase name, with the resolved lowercase name of `<C>`
/// and whether it keeps the pivot's timestamps; whether P2R-470 admits it is the relations'
/// verdict (P2R-786).
fn belongs_to_many(
    members: &ModelMembers<'_, '_>,
    names: &ResolvedNames<'_>,
) -> HashMap<Vec<u8>, Attached> {
    let mut found = HashMap::new();
    for &(method, _) in &members.kept {
        let Some((called, arguments, links)) = this_call(method) else {
            continue;
        };
        if called != b"belongsToMany" {
            continue;
        }
        let class = match arguments.arguments.iter().collect::<Vec<_>>().as_slice() {
            [Argument::Positional(positional)] if positional.ellipsis.is_none() => {
                match positional.value {
                    Expression::Access(Access::ClassConstant(access))
                        if matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                            if constant.value.eq_ignore_ascii_case(b"class")) =>
                    {
                        match access.class {
                            Expression::Identifier(identifier) => {
                                Some(resolved(names, identifier, identifier.value()))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let timestamps = match links.as_slice() {
            [] => Some(false),
            [link]
                if link.argument_list.arguments.is_empty()
                    && matches!(&link.method, ClassLikeMemberSelector::Identifier(name)
                    if name.value == b"withTimestamps") =>
            {
                Some(true)
            }
            _ => None,
        };
        if let (Some(class), Some(timestamps)) = (class, timestamps) {
            found.insert(
                method.name.value.to_ascii_lowercase(),
                Attached {
                    related: class.to_ascii_lowercase(),
                    timestamps,
                    name: method.name.value.to_vec(),
                    pivot_columns: None,
                },
            );
        }
    }
    found
}

/// A relation method of P2R-786.
#[derive(Clone)]
pub(super) struct Attached {
    /// The resolved lowercase name of the related model.
    pub(super) related: Vec<u8>,
    /// Whether the pivot keeps its timestamps (`withTimestamps()`).
    pub(super) timestamps: bool,
    /// The method's name as written, which the property of the same name reads.
    pub(super) name: Vec<u8>,
    /// The columns of the pivot table after the migrations, `None` where they are unknown
    /// (P2R-799).
    pub(super) pivot_columns: Option<Vec<String>>,
}

/// Tells Mago that each model of `models` has a property for each relation of P2R-786
/// that P2R-470 admits, of type `Collection<int, <C>>`.
fn tell_attached(codebase: &mut CodebaseMetadata, models: &[Model]) {
    for model in models {
        for (lower, attached) in &model.belongs_to_many {
            let related_struct = models
                .iter()
                .any(|other| other.key == attached.related && other.fields.is_ok());
            if !matches!(model.relations.get(lower), Some(Ok(()))) || !related_struct {
                continue;
            }
            let Some(related) = codebase
                .get_class_like(&attached.related)
                .map(|class| class.name)
            else {
                continue;
            };
            let element =
                TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(related))));
            let collection = TNamedObject::new_with_type_parameters(
                mago_word::word("Illuminate\\Database\\Eloquent\\Collection"),
                Some(vec![ttype::get_int(), element]),
            );
            let ty = TUnion::from_atomic(TAtomic::Object(TObject::Named(collection)));
            let Some(class) = codebase
                .class_likes
                .values_mut()
                .find(|class| class.name.as_bytes().eq_ignore_ascii_case(&model.key))
            else {
                continue;
            };
            let name = mago_word::word(format!("${}", String::from_utf8_lossy(&attached.name)));
            let mut property =
                PropertyMetadata::new(VariableIdentifier(name), MetadataFlags::READONLY);
            property.type_metadata = Some(TypeMetadata::new(ty, class.span));
            class.magic_properties.insert(name, property);
            let owner = class.name;
            class.magic_property_ids.insert(name, owner);
        }
    }
}

/// `Ok` for a relation method that P2R-470 admits, or the first of its conditions, in its
/// order, that the method fails (P2R-472).
fn relation_verdict(
    method: &Method<'_>,
    names: &ResolvedNames<'_>,
    codebase: &CodebaseMetadata,
    included: &HashSet<FileId>,
    columns: &[Column],
) -> Result<(), String> {
    let form = MemberForm::of_method(method, names);
    // PHP gives these names their own rules (`__clone(): HasMany` fails to compile), which
    // Mago does not check.
    if form.name.starts_with(b"__") {
        return Err(
            "a relation method whose name starts with __ is not supported, because PHP gives such names their own rules (P2R-472)"
                .to_owned(),
        );
    }
    // After create Laravel reads a column the map left out through a relation of its name.
    if let Some(column) = columns
        .iter()
        .find(|column| column.name.as_bytes().eq_ignore_ascii_case(&form.name))
    {
        return Err(format!(
            "a relation method named like the column {} of its table is not supported, because after create Laravel reads that column through the relation when the map leaves it out (P2R-472)",
            column.name
        ));
    }
    let refused = if form.parameters != 0 {
        Some("a relation method with a parameter is not supported (P2R-472)")
    } else if !form.only(ModifierKind::Public) {
        Some("a relation method is supported only with the one modifier public (P2R-472)")
    } else if !form.attribute_groups.is_empty() {
        Some("an attribute on a relation method is not supported, #[\\Override] too (P2R-472)")
    } else if form.by_reference {
        Some("a relation method that returns by reference is not supported (P2R-472)")
    } else {
        None
    };
    if let Some(message) = refused {
        return Err(message.to_owned());
    }
    let helper = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
        Some(
            Hint::Nullable(_) | Hint::Union(_) | Hint::Intersection(_) | Hint::Parenthesized(_),
        ) => {
            return Err(
                "a relation method with a nullable, union or intersection return type is not supported (P2R-472)"
                    .to_owned(),
            );
        }
        Some(Hint::Identifier(identifier)) => {
            let class = resolved(names, identifier, identifier.value());
            let declared = codebase
                .get_class_like(&class)
                .is_some_and(|found| included.contains(&found.span.file_id));
            class
                .strip_prefix(RELATIONS)
                .and_then(|short| RELATION_HELPERS.iter().find(|(name, _)| *name == short))
                .filter(|_| declared)
                .map(|(_, helper)| *helper)
        }
        _ => None,
    };
    let Some(helper) = helper else {
        return Err("a relation method is supported only with the return type BelongsTo, HasMany, HasOne, BelongsToMany, HasManyThrough, HasOneThrough, MorphTo, MorphMany or MorphOne of Illuminate\\Database\\Eloquent\\Relations, declared in an included file (P2R-472)".to_owned());
    };
    let Some((called, arguments, links)) = this_call(method) else {
        return Err(
            "the body of a relation method is supported only as one return $this-><helper>(..);, with the links of P2R-481 after the helper (P2R-472)"
                .to_owned(),
        );
    };
    if called != helper {
        return Err(format!(
            "a relation method of this return type is supported only as return $this->{}(..); (P2R-472)",
            String::from_utf8_lossy(helper)
        ));
    }
    let admitted = |argument: &Argument<'_>| match argument {
        Argument::Positional(positional) if positional.ellipsis.is_none() => {
            match positional.value {
                Expression::Literal(Literal::String(string)) => plain_string(string),
                Expression::Access(Access::ClassConstant(access)) => {
                    matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                        if constant.value.eq_ignore_ascii_case(b"class"))
                        && matches!(access.class, Expression::Identifier(identifier)
                            if codebase.class_exists(&resolved(names, identifier, identifier.value())))
                }
                _ => false,
            }
        }
        _ => false,
    };
    if !arguments.arguments.iter().all(admitted) {
        return Err("an argument of a relation helper is supported only as a positional string literal whose escapes PHP accepts (P2R-49) or X::class naming a class (P2R-472)".to_owned());
    }
    if let Some(link) = links.iter().find(|link| !admitted_link(link, helper)) {
        let call = match &link.method {
            ClassLikeMemberSelector::Identifier(name) => {
                format!("the call {}(..)", String::from_utf8_lossy(name.value))
            }
            _ => "a call with a dynamic name".to_owned(),
        };
        return Err(format!(
            "{call} chained after a relation helper is not supported; only withTimestamps(), withPivot('..') and wherePivotNull('..') after belongsToMany, and limit(n) and with('..'), each with literal arguments, are (P2R-482)"
        ));
    }
    Ok(())
}

/// True for a type that names a class of Laravel's relations, also inside `?`, a union or
/// an intersection (P2R-472).
fn names_relation(hint: &Hint<'_>, names: &ResolvedNames<'_>) -> bool {
    match hint {
        Hint::Identifier(identifier) => {
            resolved(names, identifier, identifier.value()).starts_with(RELATIONS)
        }
        Hint::Nullable(nullable) => names_relation(nullable.hint, names),
        Hint::Union(union) => {
            names_relation(union.left, names) || names_relation(union.right, names)
        }
        Hint::Intersection(intersection) => {
            names_relation(intersection.left, names) || names_relation(intersection.right, names)
        }
        Hint::Parenthesized(inner) => names_relation(inner.hint, names),
        _ => false,
    }
}

/// The name and arguments of the call on `$this` in a body that is one `return
/// $this-><name>(..);`, with the calls chained after it in source order (P2R-470, P2R-481).
#[allow(clippy::type_complexity)]
fn this_call<'a>(
    method: &Method<'a>,
) -> Option<(&'a [u8], &'a ArgumentList<'a>, Vec<&'a MethodCall<'a>>)> {
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    let [
        Statement::Return(Return {
            value: Some(value), ..
        }),
    ] = block.statements.as_slice()
    else {
        return None;
    };
    let mut expression: &'a Expression<'a> = value;
    let mut links = Vec::new();
    loop {
        let Expression::Call(Call::Method(call)) = expression else {
            return None;
        };
        if matches!(call.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
        {
            let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                return None;
            };
            links.reverse();
            return Some((name.value, &call.argument_list, links));
        }
        links.push(call);
        expression = call.object;
    }
}

/// True for a call chained after the relation helper `helper` that P2R-481 admits.
fn admitted_link(link: &MethodCall<'_>, helper: &[u8]) -> bool {
    let ClassLikeMemberSelector::Identifier(name) = &link.method else {
        return false;
    };
    let mut values = Vec::new();
    for argument in link.argument_list.arguments.iter() {
        match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                values.push(positional.value);
            }
            _ => return false,
        }
    }
    let text = |value: &&Expression<'_>| matches!(value, Expression::Literal(Literal::String(string)) if plain_string(string));
    let pivot = helper == b"belongsToMany";
    match name.value {
        b"withTimestamps" => pivot && values.is_empty(),
        b"withPivot" => pivot && !values.is_empty() && values.iter().all(text),
        b"wherePivotNull" => pivot && values.len() == 1 && values.iter().all(text),
        b"limit" => matches!(
            values.as_slice(),
            [Expression::Literal(Literal::Integer(_))]
        ),
        b"with" => !values.is_empty() && values.iter().all(text),
        _ => false,
    }
}

/// True for a string literal whose escapes P2R-49 accepts. PHP refuses to parse an escape
/// such as "\u{zz}", which Mago accepts, and a left-out method never reaches P2R-49.
fn plain_string(string: &LiteralString<'_>) -> bool {
    let double_quoted = matches!(string.kind, LiteralStringKind::DoubleQuoted);
    expressions::literal_text(double_quoted, string.raw, string.value).is_ok()
}

/// True when `Model` itself declares a `getRouteKeyName` that is not private, as Laravel's
/// does, which PHP needs for an `#[\Override]` on the model's own. A method that `Model`
/// takes from a trait, an interface or a parent does not count: a trait use can alias it to
/// private, which only over-stops on a stand-in `Model` (P2R-480).
fn model_route_key(codebase: &CodebaseMetadata) -> bool {
    codebase
        .get_method(MODEL, b"getroutekeyname")
        .and_then(|method| method.method_metadata.as_ref())
        .is_some_and(|method| method.visibility != Visibility::Private)
}

/// `Ok` for a `getRouteKeyName` that P2R-480 admits, or the message of P2R-482. Its one
/// attribute, if any, resolves to `\Override` here, as P2R-401 refuses any other;
/// `inherited` is what `model_route_key` says.
fn route_key_verdict(
    method: &Method<'_>,
    names: &ResolvedNames<'_>,
    inherited: bool,
) -> Result<(), String> {
    let form = MemberForm::of_method(method, names);
    // PHP refuses an #[\Override] that overrides nothing, as on a stand-in Model, and it
    // does not count a trait of the model itself; it also fails to parse an empty #[],
    // which Mago accepts.
    let attribute = match form.attribute_groups.as_slice() {
        [] => true,
        [group] if matches!(group.attributes.as_slice(), [attribute] if attribute.name == b"override") => {
            inherited
        }
        _ => false,
    };
    let body = matches!(&method.body, MethodBody::Concrete(block)
        if matches!(block.statements.as_slice(), [Statement::Return(Return {
            value: Some(Expression::Literal(Literal::String(string))), ..
        })] if plain_string(string)));
    if attribute
        && body
        && form.only(ModifierKind::Public)
        && form.parameters == 0
        && !form.by_reference
        && matches!(
            method.return_type_hint.as_ref().map(|hint| &hint.hint),
            Some(Hint::String(_))
        )
    {
        Ok(())
    } else {
        Err("getRouteKeyName is supported only as public function getRouteKeyName(): string { return '<text>'; } with a string whose escapes PHP accepts, and with no attribute or with #[\\Override] when Model declares a getRouteKeyName that is not private (P2R-482)".to_owned())
    }
}

/// The lowercase names of the methods of Eloquent's model, of the traits the model `class`
/// uses (`SoftDeletes` calls `getDeletedAtColumn` on every model it builds) and of their
/// traits at any depth, which a method of the model would override (P2R-401).
fn model_methods(
    codebase: &CodebaseMetadata,
    class: &Class<'_>,
    names: &ResolvedNames<'_>,
) -> HashSet<Vec<u8>> {
    let mut pending: Vec<Vec<u8>> = vec![MODEL.to_vec()];
    for member in class.members.iter() {
        if let ClassLikeMember::TraitUse(trait_use) = member {
            pending.extend(
                trait_use
                    .trait_names
                    .iter()
                    .map(|name| resolved(names, name, name.value())),
            );
        }
    }
    with_traits(codebase, pending)
        .into_iter()
        .flat_map(|class| class.methods.iter())
        .map(|method| method.as_bytes().to_ascii_lowercase())
        .collect()
}

/// `protected function casts(): array { return [..]; }` with a literal map and no attribute.
fn casts_method(
    method: &Method<'_>,
    names: &ResolvedNames<'_>,
) -> Option<HashMap<String, Option<Kind>>> {
    let form = MemberForm::of_method(method, names);
    let returns_array =
        matches!(&method.return_type_hint, Some(hint) if matches!(hint.hint, Hint::Array(_)));
    // PHP checks an attribute's arguments and an #[\Override] when it loads the class, and
    // the output leaves the method out, so nothing else would see them.
    if !form.only(ModifierKind::Protected)
        || !returns_array
        || form.by_reference
        || form.parameters != 0
        || !form.attribute_groups.is_empty()
    {
        return None;
    }
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    match block.statements.as_slice() {
        [
            Statement::Return(Return {
                value: Some(value), ..
            }),
        ] => cast_map(value),
        _ => None,
    }
}

/// The map of a `$casts` literal: each column with the kind its cast gives, or none for a
/// cast that leaves the column out (P2R-402).
fn cast_map(expression: &Expression<'_>) -> Option<HashMap<String, Option<Kind>>> {
    let Expression::Array(array) = expression else {
        return None;
    };
    let mut map = HashMap::new();
    for element in array.elements.iter() {
        let ArrayElement::KeyValue(entry) = element else {
            return None;
        };
        let column = string_literal(entry.key)?;
        let kind = match entry.value {
            Expression::Literal(Literal::String(_)) => {
                match string_literal(entry.value)?.as_str() {
                    "int" | "integer" => Some(Kind::Int),
                    "string" => Some(Kind::Text),
                    "bool" | "boolean" => Some(Kind::Bool),
                    // Kept only where the model's tag types the column (P2R-405).
                    "datetime" => Some(Kind::Date),
                    _ => None,
                }
            }
            value if class_name_literal(value) => None,
            _ => return None,
        };
        map.insert(column, kind);
    }
    Some(map)
}

/// True for `C::class`.
fn class_name_literal(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Access(Access::ClassConstant(access))
        if matches!(access.class, Expression::Identifier(_))
            && matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
                if constant.value.eq_ignore_ascii_case(b"class")))
}

/// True for a string, or a list or map of strings and `C::class`.
fn plain_literal(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Literal(Literal::String(string)) => string.value.is_some(),
        Expression::Array(array) => array.elements.iter().all(|element| match element {
            ArrayElement::Value(value) => {
                string_literal(value.value).is_some() || class_name_literal(value.value)
            }
            ArrayElement::KeyValue(entry) => {
                string_literal(entry.key).is_some()
                    && (string_literal(entry.value).is_some() || class_name_literal(entry.value))
            }
            _ => false,
        }),
        _ => false,
    }
}

/// Tells Mago each field of the model as a property PHP reads through `__get`, as a
/// `@property` tag would, replacing a tag of the same name (P2R-403).
/// Laravel forwards `M::create(..)`, `M::find(..)` and `M::findOrFail(..)` through
/// `__callStatic`, which Mago types as mixed. A patch of Eloquent's model gives them to Mago
/// as `@method static`, typed as the forms of sections 42 and 43 convert them; a model of an
/// include that declares one of them for real keeps its own (P2R-411, P2R-412, P2R-421).
fn tell_static_forms(codebase: &mut CodebaseMetadata, version: PHPVersion) {
    let Some(model) = codebase.get_class_like(MODEL) else {
        return;
    };
    let declares = |name: &[u8]| {
        model
            .methods
            .iter()
            .any(|method| method.as_bytes().eq_ignore_ascii_case(name))
    };
    if declares(b"create") || declares(b"find") || declares(b"findorfail") {
        return;
    }
    let source = "<?php\n\nnamespace Illuminate\\Database\\Eloquent;\n\n/**\n * @method static static create(array<string, mixed> $attributes = [])\n * @method static static|null find(int $id)\n * @method static static findOrFail(int $id)\n */\nabstract class Model\n{\n}\n";
    let file = File::new(
        Cow::Borrowed(b"php2rust://eloquent-model-patch.php"),
        FileType::Patch,
        None,
        Cow::Borrowed(source.as_bytes()),
    );
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    let names = NameResolver::new(&arena).resolve(program);
    let mut patch = scan_program(&arena, &file, program, &names, version);
    patch.convert_partial_to_patch();
    codebase.extend(patch);
    codebase.apply_patches_pass();
    // The pass adds the methods to the class; their own entries it leaves to the scanner of
    // a declaration, which a pseudo method has none of.
    let added: Vec<_> = codebase
        .patch_function_likes
        .iter()
        .filter(|(key, _)| !codebase.function_likes.contains_key(*key))
        .map(|(key, function)| (*key, function.clone()))
        .collect();
    codebase.function_likes.extend(added);
}

fn tell(codebase: &mut CodebaseMetadata, key: &[u8], fields: &[Field]) {
    let Some(class) = codebase
        .class_likes
        .values_mut()
        .find(|class| class.name.as_bytes().eq_ignore_ascii_case(key))
    else {
        return;
    };
    for field in fields {
        let name = mago_word::word(format!("${}", field.column));
        let ty = match field.kind {
            Kind::Int => ttype::get_int(),
            Kind::Text => ttype::get_string(),
            Kind::Bool => ttype::get_bool(),
            // The model's own `Carbon` tag stays, which types each read (P2R-405).
            Kind::Untyped | Kind::Date => continue,
        };
        let ty = if field.nullable { ty.as_nullable() } else { ty };
        let mut property = PropertyMetadata::new(VariableIdentifier(name), MetadataFlags::empty());
        property.type_metadata = Some(TypeMetadata::new(ty, class.span));
        class.magic_properties.insert(name, property);
        let owner = class.name;
        class.magic_property_ids.insert(name, owner);
    }
}

/// A file of `--migrations`: the path its reasons print, and its bytes, or none when it
/// could not be read or is not UTF-8 (P2R-400).
#[derive(Clone)]
pub struct Migration {
    pub shown: String,
    pub source: Option<Vec<u8>>,
}

/// The Rust type a column reads as, or none for a date, boolean, decimal or float column,
/// whose PHP type a cast may still give; `Bool` comes from a cast only (P2R-400, P2R-402).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Int,
    Text,
    Bool,
    Untyped,
    /// A date the struct holds as the text the database stores, read as a `PhpDateTime`
    /// where PHP reads it (P2R-405).
    Date,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Column {
    pub(super) name: String,
    pub(super) kind: Kind,
    pub(super) nullable: bool,
    /// The database stores a default when an insert does not name the column (P2R-411).
    pub(super) default: bool,
    /// `id()`, an auto-increment key that the database numbers (P2R-410).
    pub(super) increments: bool,
    /// `float()` or `double()`, whose values SQLite stores as REAL (P2R-411).
    pub(super) real: bool,
    /// An index, unique or primary key starts with the column, so SQLite may walk it for an
    /// order by the column (P2R-793).
    pub(super) indexed: bool,
}

/// A table after the migrations: its columns in the order of their first declaration, or
/// the reason it is unknown, with the migration and line of that form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Table {
    Known(Vec<Column>),
    Unknown(String),
}

pub(super) type Tables = HashMap<String, Table>;

/// Folds the `up()` of each migration, in order, into the tables (P2R-400). `keyed` maps
/// the lowercase name of each model of the input with an int key to its short name, which
/// `foreignIdFor` names its column after.
pub(super) fn fold(migrations: &[Migration], keyed: &HashMap<Vec<u8>, String>) -> (Tables, Seeds) {
    let mut tables = Tables::new();
    let mut seeds = Seeds::default();
    // True once a form the tool does not read may have changed any table, also one it has
    // not seen, which a later hasTable guard may then find.
    let mut unsure = false;
    for migration in migrations {
        let Some(source) = &migration.source else {
            unknown_all(
                &mut tables,
                format!("{}: the file cannot be read as UTF-8", migration.shown),
            );
            unsure = true;
            continue;
        };
        let file = File::ephemeral(
            Cow::Owned(migration.shown.clone().into_bytes()),
            Cow::Owned(source.clone()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        if !program.errors.is_empty() {
            unknown_all(
                &mut tables,
                format!("{}: the file does not parse", migration.shown),
            );
            unsure = true;
            continue;
        }
        let names = NameResolver::new(&arena).resolve(program);
        let reader = Reader {
            file: &file,
            shown: &migration.shown,
            names: &names,
            keyed,
        };
        let Some((class, up)) = reader.up(program) else {
            unknown_all(
                &mut tables,
                format!(
                    "{}: the file is not a migration of the form the tool reads",
                    migration.shown
                ),
            );
            unsure = true;
            continue;
        };
        let seeder = SeedWalk { reader: &reader };
        for member in class.members.iter() {
            let down = matches!(member, ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(b"down"));
            if !down {
                seeder.walk_class_like_member(member, &mut seeds);
            }
        }
        // A migration that only changes rows changes no table.
        if reader.rows_only(class) {
            continue;
        }
        for statement in up.statements.iter() {
            reader.statement(statement, &mut tables, &mut unsure);
        }
    }
    (tables, seeds)
}

/// The tables that the migrations write rows into, which the store, empty when it starts,
/// does not hold (P2R-410).
#[derive(Debug, Default)]
pub(super) struct Seeds {
    tables: HashSet<String>,
    /// A `DB::table(..)` names its table by something other than a string literal of only
    /// letters, digits and `_`.
    any: bool,
}

/// Finds the tables `DB::table(..)` names in a migration.
struct SeedWalk<'r, 'n> {
    reader: &'r Reader<'n>,
}

impl<'ast, 'arena> Walker<'ast, 'arena, Seeds> for SeedWalk<'_, '_> {
    fn walk_in_call(&self, call: &'ast Call<'arena>, seeds: &mut Seeds) {
        let Call::StaticMethod(call) = call else {
            return;
        };
        let table = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"table"));
        if !table || !self.reader.facade(call.class, "db") {
            return;
        }
        // SQLite matches a table name in any case, and an alias or schema (`roles as r`,
        // `main.roles`) may name any table.
        match sole_argument(&call.argument_list).and_then(string_literal) {
            Some(name) if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {
                seeds.tables.insert(name.to_ascii_lowercase());
            }
            _ => seeds.any = true,
        }
    }
}

/// Makes every table that exists unknown, keeping the first reason of one that already is.
fn unknown_all(tables: &mut Tables, reason: String) {
    for table in tables.values_mut() {
        if matches!(table, Table::Known(_)) {
            *table = Table::Unknown(reason.clone());
        }
    }
}

/// Laravel's snake case: an `_` before each capital letter that follows another character,
/// then lower case (`VATRate` gives `v_a_t_rate`).
pub(super) fn laravel_snake(name: &str) -> String {
    let mut out = String::new();
    for (at, character) in name.chars().enumerate() {
        if at > 0 && character.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(character.to_ascii_lowercase());
    }
    out
}

/// The table of a model without `$table`: Laravel's snake case of its short name with the
/// last word in the regular plural (P2R-401).
pub(super) fn table_name(short: &str) -> String {
    let snake = laravel_snake(short);
    let consonant_y = snake.len() > 1
        && snake.ends_with('y')
        && !matches!(
            snake.as_bytes()[snake.len() - 2],
            b'a' | b'e' | b'i' | b'o' | b'u'
        );
    if consonant_y {
        format!("{}ies", &snake[..snake.len() - 1])
    } else if ["s", "x", "ch", "sh"]
        .iter()
        .any(|end| snake.ends_with(end))
    {
        format!("{snake}es")
    } else {
        format!("{snake}s")
    }
}

/// Reads the forms of one migration.
struct Reader<'r> {
    file: &'r File,
    shown: &'r str,
    names: &'r ResolvedNames<'r>,
    keyed: &'r HashMap<Vec<u8>, String>,
}

impl Reader<'_> {
    /// The reason that names this migration and the line of `node`.
    fn reason(&self, node: &impl HasSpan, what: &str) -> String {
        let line = self.file.line_number(node.span().start.offset) + 1;
        format!("{}:{line}: {what}", self.shown)
    }

    /// The lowercase fully qualified name of a class name.
    fn resolved(&self, identifier: &Identifier<'_>) -> Vec<u8> {
        let full = self
            .names
            .resolve(&identifier.span().start)
            .unwrap_or(identifier.value());
        full.strip_prefix(b"\\")
            .unwrap_or(full)
            .to_ascii_lowercase()
    }

    /// The class and the body of `up()` of `return new class extends Migration { .. };`, the
    /// file's last top-level statement. A class with a method that Laravel or PHP calls
    /// besides `up()`, or that may hide code a read runs, is not of this form.
    fn up<'p, 'a>(
        &self,
        program: &'p Program<'a>,
    ) -> Option<(&'p AnonymousClass<'a>, &'p Block<'a>)> {
        let last = program
            .statements
            .iter()
            .rfind(|statement| !matches!(statement, Statement::Noop(_)))?;
        // Laravel runs code before the return when it requires the file; inline text (a
        // byte order mark, a blank line before `<?php`) only prints.
        let code = program.statements.iter().filter(|statement| {
            !matches!(
                statement,
                Statement::OpeningTag(_)
                    | Statement::ClosingTag(_)
                    | Statement::Inline(_)
                    | Statement::Declare(_)
                    | Statement::Use(_)
                    | Statement::Noop(_)
            )
        });
        // PHP refuses inline text before a `declare`, so Laravel stops at that file.
        let inline = program
            .statements
            .iter()
            .any(|statement| matches!(statement, Statement::Inline(_)));
        let declare = program
            .statements
            .iter()
            .any(|statement| matches!(statement, Statement::Declare(_)));
        if code.count() != 1 || (inline && declare) {
            return None;
        }
        let Statement::Return(Return {
            value: Some(Expression::AnonymousClass(class)),
            ..
        }) = last
        else {
            return None;
        };
        let extends = class.extends.as_ref()?;
        let [parent] = extends.types.as_slice() else {
            return None;
        };
        if self.resolved(parent) != b"illuminate\\database\\migrations\\migration" {
            return None;
        }
        // Laravel calls these itself (shouldRun() and getConnection() before up(), the
        // magic methods when it builds, clones or drops the object, or reads through it).
        let should_run = class.members.iter().any(|member| {
            matches!(member, ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(b"shouldRun")
                    || method.name.value.eq_ignore_ascii_case(b"getConnection")
                    || method.name.value.starts_with(b"__"))
        });
        // PHP rejects a second method, property or constant of one name and a modifier
        // written twice, so Laravel stops there; a property name starts with `$`, and a
        // constant's gets `::`.
        let mut seen: HashSet<Vec<u8>> = HashSet::new();
        let doubled = class.members.iter().any(|member| match member {
            ClassLikeMember::Method(method) => {
                !seen.insert(method.name.value.to_ascii_lowercase())
                    || classes::doubled_modifier(&method.modifiers).is_some()
            }
            ClassLikeMember::Property(Property::Plain(plain)) => {
                plain
                    .items
                    .iter()
                    .any(|item| !seen.insert(item.variable().name.to_vec()))
                    || classes::doubled_modifier(&plain.modifiers).is_some()
            }
            ClassLikeMember::Constant(constant) => {
                constant
                    .items
                    .iter()
                    .any(|item| !seen.insert([b"::", item.name.value].concat()))
                    || classes::doubled_modifier(&constant.modifiers).is_some()
            }
            _ => false,
        });
        // PHP 8.5 allows a closure in a constant expression, and a hook runs on a property
        // read: either may hold code that a property or constant read in up() runs.
        let mut hidden = false;
        for member in class.members.iter() {
            match member {
                ClassLikeMember::Property(Property::Hooked(_)) => hidden = true,
                ClassLikeMember::Property(property) => {
                    HasClosure.walk_property(property, &mut hidden)
                }
                ClassLikeMember::Constant(constant) => {
                    HasClosure.walk_class_like_constant(constant, &mut hidden);
                }
                ClassLikeMember::Method(method) => {
                    HasClosure
                        .walk_function_like_parameter_list(&method.parameter_list, &mut hidden);
                }
                _ => {}
            }
        }
        if should_run || doubled || hidden {
            return None;
        }
        let up = class.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(b"up")
                    && method.parameter_list.parameters.is_empty()
                    && method
                        .modifiers
                        .iter()
                        .all(|m| matches!(m, Modifier::Public(_)))
                    && method
                        .return_type_hint
                        .as_ref()
                        .is_none_or(|hint| matches!(hint.hint, Hint::Void(_))) =>
            {
                match &method.body {
                    MethodBody::Concrete(block) => Some(block),
                    MethodBody::Abstract(_) => None,
                }
            }
            _ => None,
        })?;
        Some((class, up))
    }

    /// True when every call in the class, `down()` aside, is one that changes rows only: a
    /// chain on `DB::table(..)`, `DB::raw(..)`, `now()`, `date(..)`, `count(..)`,
    /// `Carbon::now()` or a call of a method the class declares (P2R-400).
    fn rows_only(&self, class: &AnonymousClass<'_>) -> bool {
        let own: Vec<Vec<u8>> = class
            .members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::Method(method) => Some(method.name.value.to_ascii_lowercase()),
                _ => None,
            })
            .collect();
        let walker = RowsOnly { reader: self, own };
        let mut rows = true;
        for member in class.members.iter() {
            let down = matches!(member, ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(b"down"));
            if !down {
                walker.walk_class_like_member(member, &mut rows);
            }
        }
        rows
    }

    /// True for the facade `facade` (`schema`, `db`), by its full name or by Laravel's
    /// global alias.
    fn facade(&self, expression: &Expression<'_>, facade: &str) -> bool {
        let Expression::Identifier(identifier) = expression else {
            return false;
        };
        let name = self.resolved(identifier);
        name == facade.as_bytes()
            || name == format!("illuminate\\support\\facades\\{facade}").as_bytes()
    }

    /// Applies one statement of `up()` to the tables.
    fn statement(&self, statement: &Statement<'_>, tables: &mut Tables, unsure: &mut bool) {
        if let Some((create, table, closure)) = self.schema_call(statement) {
            self.apply(statement, create, table, closure, tables);
            return;
        }
        // `if (! Schema::hasTable('t')) { Schema::create('t', ..); }` creates a missing `t`;
        // after a form the tool does not read, `t` may exist without its knowing.
        if let Some((table, inner)) = self.guarded_create(statement) {
            if tables.contains_key(&table) {
                return;
            }
            if *unsure {
                let reason = self.reason(
                    statement,
                    "a hasTable guard after a form the tool does not read",
                );
                tables.insert(table, Table::Unknown(reason));
            } else if let Some((true, _, closure)) = self.schema_call(inner) {
                self.apply(inner, true, table, closure, tables);
            }
            return;
        }
        // A chain on `DB::table(..)` changes rows, not columns, when its arguments call only
        // the forms of a rows-only migration; a callback of chunk() may call Schema.
        if let Statement::Expression(expression) = statement
            && self.on_db_table(expression.expression)
        {
            let walker = RowsOnly {
                reader: self,
                own: Vec::new(),
            };
            let mut rows = true;
            walker.walk_expression(expression.expression, &mut rows);
            if rows {
                return;
            }
        }
        unknown_all(
            tables,
            self.reason(
                statement,
                "a statement other than Schema::create, Schema::table and a DB::table chain",
            ),
        );
        *unsure = true;
    }

    /// `Schema::create('<t>', <closure>);` or `Schema::table('<t>', <closure>);`: whether it
    /// creates, the table, and the closure.
    fn schema_call<'s, 'a>(
        &self,
        statement: &'s Statement<'a>,
    ) -> Option<(bool, String, &'s Expression<'a>)> {
        let Statement::Expression(expression) = statement else {
            return None;
        };
        let Expression::Call(Call::StaticMethod(call)) = expression.expression else {
            return None;
        };
        if !self.facade(call.class, "schema") {
            return None;
        }
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            return None;
        };
        let create = if method.value.eq_ignore_ascii_case(b"create") {
            true
        } else if method.value.eq_ignore_ascii_case(b"table") {
            false
        } else {
            return None;
        };
        let [table, closure] = positional(&call.argument_list)?;
        Some((create, string_literal(table)?, closure))
    }

    /// `if (! Schema::hasTable('<t>')) { <one statement> }` with no else: the table and the
    /// statement.
    fn guarded_create<'s, 'a>(
        &self,
        statement: &'s Statement<'a>,
    ) -> Option<(String, &'s Statement<'a>)> {
        let Statement::If(condition) = statement else {
            return None;
        };
        let IfBody::Statement(body) = &condition.body else {
            return None;
        };
        if !body.else_if_clauses.is_empty() || body.else_clause.is_some() {
            return None;
        }
        let Expression::UnaryPrefix(not) = condition.condition else {
            return None;
        };
        if !matches!(not.operator, UnaryPrefixOperator::Not(_)) {
            return None;
        }
        let Expression::Call(Call::StaticMethod(call)) = not.operand else {
            return None;
        };
        let has_table = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"hasTable"));
        if !has_table || !self.facade(call.class, "schema") {
            return None;
        }
        let [table] = positional(&call.argument_list)?;
        let table = string_literal(table)?;
        let inner = match body.statement {
            Statement::Block(block) => match block.statements.as_slice() {
                [only] => only,
                _ => return None,
            },
            other => other,
        };
        match self.schema_call(inner) {
            Some((true, created, _)) if created == table => Some((table, inner)),
            _ => None,
        }
    }

    /// True for a chain of calls whose innermost receiver is `DB::table(..)` and that does
    /// not reach the connection, which runs any statement.
    fn on_db_table(&self, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Call(Call::Method(call)) => {
                !runs_any_statement(&call.method) && self.on_db_table(call.object)
            }
            Expression::Call(Call::StaticMethod(call)) => {
                self.facade(call.class, "db")
                    && matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
                        if method.value.eq_ignore_ascii_case(b"table"))
            }
            _ => false,
        }
    }

    /// Creates or changes `table` by the body of `closure`.
    fn apply(
        &self,
        statement: &Statement<'_>,
        create: bool,
        table: String,
        closure: &Expression<'_>,
        tables: &mut Tables,
    ) {
        let mut columns = match (create, tables.get(&table)) {
            (true, None) => Vec::new(),
            (false, Some(Table::Known(columns))) => columns.clone(),
            (false, Some(Table::Unknown(_))) => return,
            (true, Some(_)) => {
                let reason = self.reason(statement, "Schema::create of a table that exists");
                tables.insert(table, Table::Unknown(reason));
                return;
            }
            (false, None) => {
                let reason = self.reason(
                    statement,
                    "Schema::table of a table that no migration creates",
                );
                tables.insert(table, Table::Unknown(reason));
                return;
            }
        };
        let result = self.body(closure, &mut columns);
        let folded = match result {
            Ok(()) => Table::Known(columns),
            Err(reason) => Table::Unknown(reason),
        };
        tables.insert(table, folded);
    }

    /// Applies the body of a `function (Blueprint $table) { .. }` closure to `columns`.
    fn body(&self, closure: &Expression<'_>, columns: &mut Vec<Column>) -> Result<(), String> {
        let Expression::Closure(closure) = closure else {
            return Err(self.reason(closure, "the second argument is not a closure"));
        };
        let form = closure.attribute_lists.is_empty()
            && closure.ampersand.is_none()
            && closure.use_clause.is_none()
            && closure
                .return_type_hint
                .as_ref()
                .is_none_or(|hint| matches!(hint.hint, Hint::Void(_)));
        let parameter = match closure.parameter_list.parameters.as_slice() {
            [parameter]
                if form
                    && {
                        let written = ParameterForm::of(parameter);
                        written.modifiers.is_empty()
                            && written.attribute_groups.is_empty()
                            && written.ampersand.is_none()
                            && written.ellipsis.is_none()
                            && written.default == DefaultValue::None
                    }
                    && matches!(&parameter.hint, Some(Hint::Identifier(identifier))
                        if self.resolved(identifier) == b"illuminate\\database\\schema\\blueprint") =>
            {
                parameter.variable.name
            }
            _ => {
                return Err(self.reason(
                    closure,
                    "a closure other than function (Blueprint $table) with or without static and void",
                ));
            }
        };
        for statement in closure.body.statements.iter() {
            let Statement::Expression(expression) = statement else {
                return Err(
                    self.reason(statement, "a statement other than a call on the Blueprint")
                );
            };
            let Some(chain) = chain(expression.expression, parameter) else {
                return Err(
                    self.reason(statement, "a statement other than a call on the Blueprint")
                );
            };
            self.declaration(statement, &chain, columns)?;
        }
        Ok(())
    }

    /// Applies one chain `$table->m(..)->n(..)..` to `columns`.
    fn declaration(
        &self,
        statement: &Statement<'_>,
        chain: &[(&[u8], &ArgumentList<'_>)],
        columns: &mut Vec<Column>,
    ) -> Result<(), String> {
        let (method, arguments) = chain[0];
        let modifiers = &chain[1..];
        let unknown = |what: &str| Err(self.reason(statement, what));
        // A named argument binds what the tool reads by position when it names a
        // Blueprint method's `$column`, `$columns` or `$model` (`id(column: 'code_id')`);
        // nullable(), default() and useCurrent() go through Fluent::__call, which takes its
        // first value by any name.
        let plain = |list: &ArgumentList<'_>, read: &[&[u8]]| {
            list.arguments.iter().all(|argument| match argument {
                Argument::Positional(positional) => positional.ellipsis.is_none(),
                Argument::Named(named) => !read.is_empty() && !read.contains(&named.name.value),
            })
        };
        let nullable_named = modifiers.iter().any(|(name, list)| {
            let lower = name.to_ascii_lowercase();
            matches!(lower.as_slice(), b"nullable" | b"default" | b"usecurrent")
                && !plain(list, &[])
        });
        if !plain(arguments, &[b"column", b"columns", b"model"]) || nullable_named {
            return unknown("a named or unpacked argument in a Blueprint call");
        }
        let lower = method.to_ascii_lowercase();
        let named = |default: Option<&str>| -> Option<String> {
            match positional_list(arguments).first() {
                Some(first) => string_literal(first),
                None => default.map(str::to_owned),
            }
        };
        // Table methods that change no column, and the drop of columns.
        match lower.as_slice() {
            b"unique" | b"index" | b"primary" | b"dropforeign" | b"dropunique" | b"dropindex" => {
                if !modifiers.is_empty() {
                    return unknown("a modifier on a table method");
                }
                if matches!(lower.as_slice(), b"dropunique" | b"dropindex") {
                    return unknown(
                        "a dropped index, which changes the order SQLite reads rows in",
                    );
                }
                // The first column of a new index (P2R-793).
                if matches!(lower.as_slice(), b"unique" | b"index" | b"primary") {
                    let first = match positional_list(arguments).first() {
                        Some(Expression::Array(array)) => match array.elements.first() {
                            Some(ArrayElement::Value(value)) => string_literal(value.value),
                            _ => None,
                        },
                        Some(other) => string_literal(other),
                        None => None,
                    };
                    let Some(at) =
                        first.and_then(|name| columns.iter().position(|c| c.name == name))
                    else {
                        return unknown("an index of a column that no earlier statement declares");
                    };
                    columns[at].indexed = true;
                }
                return Ok(());
            }
            b"foreign" => {
                let fine = modifiers.iter().all(|(name, _)| {
                    [
                        &b"references"[..],
                        b"on",
                        b"ondelete",
                        b"onupdate",
                        b"cascadeondelete",
                        b"cascadeonupdate",
                        b"nullondelete",
                        b"restrictondelete",
                    ]
                    .contains(&name.to_ascii_lowercase().as_slice())
                });
                return if fine {
                    Ok(())
                } else {
                    unknown("a modifier of foreign() the tool does not read")
                };
            }
            b"dropcolumn" => {
                if !modifiers.is_empty() {
                    return unknown("a modifier on dropColumn()");
                }
                let names: Option<Vec<String>> = match positional_list(arguments).as_slice() {
                    [Expression::Array(array)] => array
                        .elements
                        .iter()
                        .map(|element| match element {
                            ArrayElement::Value(value) => string_literal(value.value),
                            _ => None,
                        })
                        .collect(),
                    [single] => string_literal(single).map(|name| vec![name]),
                    _ => None,
                };
                let Some(names) = names else {
                    return unknown("dropColumn() of a form the tool does not read");
                };
                for name in names {
                    let Some(at) = columns.iter().position(|c| c.name == name) else {
                        return unknown("dropColumn() of a column the table does not have");
                    };
                    columns.remove(at);
                }
                return Ok(());
            }
            _ => {}
        }
        // The columns a method declares, each with its name, kind and nullability.
        let declared: Vec<(Option<String>, Kind, bool)> = match lower.as_slice() {
            b"id" => vec![(named(Some("id")), Kind::Int, false)],
            b"foreignid"
            | b"biginteger"
            | b"unsignedbiginteger"
            | b"integer"
            | b"unsignedinteger"
            | b"smallinteger"
            | b"unsignedsmallinteger"
            | b"tinyinteger"
            | b"unsignedtinyinteger" => vec![(named(None), Kind::Int, false)],
            b"string" | b"char" | b"text" | b"mediumtext" | b"longtext" | b"enum" => {
                vec![(named(None), Kind::Text, false)]
            }
            b"uuid" => vec![(named(Some("uuid")), Kind::Text, false)],
            b"remembertoken" => vec![(Some("remember_token".to_owned()), Kind::Text, true)],
            b"boolean" | b"decimal" | b"float" | b"double" | b"timestamp" | b"datetime"
            | b"date" => vec![(named(None), Kind::Untyped, false)],
            // timestamps() gives a Collection, so Laravel throws on a modifier after it.
            b"timestamps" if !modifiers.is_empty() => {
                return unknown("a modifier after timestamps(), which Laravel cannot chain");
            }
            b"timestamps" => vec![
                (Some("created_at".to_owned()), Kind::Untyped, true),
                (Some("updated_at".to_owned()), Kind::Untyped, true),
            ],
            b"softdeletes" => vec![(named(Some("deleted_at")), Kind::Untyped, true)],
            b"foreignidfor" => match self.foreign_id_for(arguments) {
                Some(name) => vec![(Some(name), Kind::Int, false)],
                None => {
                    return unknown(
                        "foreignIdFor() of a class that is not a model of the input with an int key",
                    );
                }
            },
            _ => return unknown("a Blueprint method the tool does not read"),
        };
        let foreign_id = matches!(lower.as_slice(), b"foreignid" | b"foreignidfor");
        let mut nullable_set: Option<bool> = None;
        // `id()` is an auto-increment key, which the database numbers on insert.
        let mut default = lower.as_slice() == b"id";
        // Laravel's grammars write useCurrent() only for a date or time column, and then
        // over any default(..).
        let dated = matches!(
            lower.as_slice(),
            b"date" | b"datetime" | b"timestamp" | b"softdeletes"
        );
        let mut current = false;
        let mut change = false;
        let mut indexed = false;
        let mut foreign = false;
        for (name, arguments) in modifiers {
            let lower = name.to_ascii_lowercase();
            match lower.as_slice() {
                // A default the database stores when an insert does not name the column;
                // Laravel writes no default for null.
                // `\null` and `(null)` are null to PHP too.
                b"default" if !foreign => {
                    default = !match positional_list(arguments).as_slice() {
                        [value] => match unparenthesized(value) {
                            Expression::Literal(Literal::Null(_)) => true,
                            Expression::ConstantAccess(constant) => {
                                let name = constant.name.value();
                                name.strip_prefix(b"\\")
                                    .unwrap_or(name)
                                    .eq_ignore_ascii_case(b"null")
                            }
                            _ => false,
                        },
                        _ => false,
                    };
                }
                b"usecurrent" if !foreign => {
                    current = match positional_list(arguments).as_slice() {
                        [] | [Expression::Literal(Literal::True(_))] => true,
                        [Expression::Literal(Literal::False(_))] => false,
                        _ => {
                            return unknown(
                                "useCurrent() with an argument other than true or false",
                            );
                        }
                    };
                }
                // After constrained(), a modifier belongs to the foreign key, as in Laravel.
                b"nullable" if !foreign => {
                    nullable_set = match positional_list(arguments).as_slice() {
                        [] => Some(true),
                        [Expression::Literal(Literal::True(_))] => Some(true),
                        [Expression::Literal(Literal::False(_))] => Some(false),
                        _ => {
                            return unknown("nullable() with an argument other than true or false");
                        }
                    };
                }
                // Only a foreign id column makes a foreign key of it; on another column
                // Laravel keeps the modifiers after it on the column.
                b"constrained" if foreign_id => foreign = true,
                b"constrained" => {
                    return unknown("constrained() after a column that is not a foreign id");
                }
                b"change" if !foreign => change = true,
                b"unique" | b"index" | b"primary" if !foreign => indexed = true,
                b"nullable"
                | b"default"
                | b"unsigned"
                | b"cascadeondelete"
                | b"nullondelete"
                | b"restrictondelete"
                | b"cascadeonupdate"
                | b"ondelete"
                | b"onupdate"
                | b"unique"
                | b"index"
                | b"primary"
                | b"after"
                | b"comment"
                | b"usecurrent"
                | b"usecurrentonupdate" => {}
                _ => return unknown("a column modifier the tool does not read"),
            }
        }
        for (name, kind, nullable) in declared {
            let Some(name) = name else {
                return unknown("a column name that is not a string literal");
            };
            let mut column = Column {
                name,
                kind,
                nullable: nullable_set.unwrap_or(nullable),
                default: default || (current && dated),
                increments: lower.as_slice() == b"id",
                real: matches!(lower.as_slice(), b"float" | b"double"),
                indexed,
            };
            let existing = columns.iter().position(|c| c.name == column.name);
            match (change, existing) {
                // A changed column keeps its indexes.
                (true, Some(at)) => {
                    column.indexed |= columns[at].indexed;
                    columns[at] = column;
                }
                (false, None) => columns.push(column),
                (true, None) => return unknown("change() of a column the table does not have"),
                (false, Some(_)) => return unknown("a column declared again without change()"),
            }
        }
        Ok(())
    }

    /// The column of `foreignIdFor(C::class)` or `foreignIdFor(C::class, '<c>')`, when `C`
    /// is a model of the input with an int key.
    fn foreign_id_for(&self, arguments: &ArgumentList<'_>) -> Option<String> {
        let list = positional_list(arguments);
        let (class, name) = match list.as_slice() {
            [class] => (class, None),
            [class, name] => (class, Some(string_literal(name)?)),
            _ => return None,
        };
        let Expression::Access(Access::ClassConstant(access)) = class else {
            return None;
        };
        let Expression::Identifier(identifier) = access.class else {
            return None;
        };
        let is_class = matches!(&access.constant, ClassLikeConstantSelector::Identifier(constant)
            if constant.value.eq_ignore_ascii_case(b"class"));
        if !is_class {
            return None;
        }
        let short = self.keyed.get(&self.resolved(identifier))?;
        Some(name.unwrap_or_else(|| format!("{}_id", laravel_snake(short))))
    }
}

/// Finds a call, `new`, partial application, `include` or `eval` in a migration that is not
/// one of the forms that change rows only (P2R-400).
struct RowsOnly<'r, 'n> {
    reader: &'r Reader<'n>,
    /// The lowercase names of the migration's own methods.
    own: Vec<Vec<u8>>,
}

impl RowsOnly<'_, '_> {
    fn allowed(&self, call: &Call<'_>) -> bool {
        match call {
            Call::StaticMethod(call) => {
                let ClassLikeMemberSelector::Identifier(method) = &call.method else {
                    return false;
                };
                let method = method.value.to_ascii_lowercase();
                let carbon = matches!(call.class, Expression::Identifier(identifier)
                    if [&b"carbon\\carbon"[..], b"carbon\\carbonimmutable", b"illuminate\\support\\carbon"]
                        .contains(&self.reader.resolved(identifier).as_slice()));
                (self.reader.facade(call.class, "db") && (method == b"table" || method == b"raw"))
                    || (carbon && method == b"now")
            }
            Call::Method(call) => {
                // down() is not checked, so a call of it is not.
                let own = matches!(call.object, Expression::Variable(Variable::Direct(variable))
                    if variable.name == b"$this")
                    && matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
                        if self.own.contains(&method.value.to_ascii_lowercase())
                            && !method.value.eq_ignore_ascii_case(b"down"));
                own || self.chain(call)
            }
            Call::Function(call) => matches!(call.function, Expression::Identifier(identifier)
                if [&b"now"[..], b"date", b"count"]
                    .contains(&self.reader.resolved(identifier).as_slice())),
            Call::NullSafeMethod(_) => false,
        }
    }

    /// True for a call chained on `DB::table(..)`, `DB::raw(..)`, `now()` or `now()` of
    /// Carbon that does not reach the connection of a query, which runs any statement.
    fn chain(&self, call: &MethodCall<'_>) -> bool {
        !runs_any_statement(&call.method)
            && match call.object {
                Expression::Call(Call::Method(inner)) => self.chain(inner),
                Expression::Call(inner @ Call::StaticMethod(_)) => self.allowed(inner),
                Expression::Call(Call::Function(inner)) => {
                    matches!(inner.function, Expression::Identifier(identifier)
                        if self.reader.resolved(identifier) == b"now")
                }
                _ => false,
            }
    }
}

/// True for a method of a query that reaches its connection, which runs any statement
/// (`getProcessor()` runs its SQL through it), or one named by an expression.
fn runs_any_statement(method: &ClassLikeMemberSelector<'_>) -> bool {
    match method {
        ClassLikeMemberSelector::Identifier(method) => {
            method.value.eq_ignore_ascii_case(b"getConnection")
                || method.value.eq_ignore_ascii_case(b"getProcessor")
        }
        _ => true,
    }
}

/// Finds a closure, arrow function or first-class callable, which PHP 8.5 allows in a
/// constant expression.
struct HasClosure;

impl<'ast, 'arena> Walker<'ast, 'arena, bool> for HasClosure {
    fn walk_in_closure(&self, _: &'ast Closure<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_arrow_function(&self, _: &'ast ArrowFunction<'arena>, found: &mut bool) {
        *found = true;
    }

    fn walk_in_partial_application(&self, _: &'ast PartialApplication<'arena>, found: &mut bool) {
        *found = true;
    }
}

/// True for `$this`.
fn is_this(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
}

impl<'ast, 'arena> Walker<'ast, 'arena, bool> for RowsOnly<'_, '_> {
    fn walk_in_call(&self, call: &'ast Call<'arena>, rows: &mut bool) {
        if !self.allowed(call) {
            *rows = false;
        }
    }

    // `$this` as a receiver is checked by its call; anywhere else (`[$this, 'down']`, an
    // invokable) it may run a method without a call the tool sees.
    fn walk_method_call(&self, call: &'ast MethodCall<'arena>, rows: &mut bool) {
        if !is_this(call.object) {
            self.walk_expression(call.object, rows);
        }
        self.walk_class_like_member_selector(&call.method, rows);
        self.walk_argument_list(&call.argument_list, rows);
    }

    fn walk_property_access(&self, access: &'ast PropertyAccess<'arena>, rows: &mut bool) {
        if !is_this(access.object) {
            self.walk_expression(access.object, rows);
        }
        self.walk_class_like_member_selector(&access.property, rows);
    }

    fn walk_in_direct_variable(&self, variable: &'ast DirectVariable<'arena>, rows: &mut bool) {
        if variable.name == b"$this" {
            *rows = false;
        }
    }

    fn walk_in_instantiation(&self, _: &'ast Instantiation<'arena>, rows: &mut bool) {
        *rows = false;
    }

    fn walk_in_partial_application(&self, _: &'ast PartialApplication<'arena>, rows: &mut bool) {
        *rows = false;
    }

    fn walk_in_construct(&self, construct: &'ast Construct<'arena>, rows: &mut bool) {
        if !matches!(
            construct,
            Construct::Isset(_) | Construct::Empty(_) | Construct::Print(_)
        ) {
            *rows = false;
        }
    }
}

/// The calls of a chain on the variable `parameter`, innermost first, each with its method
/// name and arguments; `None` for any other expression.
fn chain<'e, 'a>(
    expression: &'e Expression<'a>,
    parameter: &[u8],
) -> Option<Vec<(&'e [u8], &'e ArgumentList<'a>)>> {
    let Expression::Call(Call::Method(call)) = expression else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(method) = &call.method else {
        return None;
    };
    let mut calls = match call.object {
        Expression::Variable(Variable::Direct(variable)) if variable.name == parameter => {
            Vec::new()
        }
        object => chain(object, parameter)?,
    };
    calls.push((method.value, &call.argument_list));
    Some(calls)
}

/// The values of the positional arguments, or none when one is named or unpacked.
fn positional_list<'l, 'a>(list: &'l ArgumentList<'a>) -> Vec<&'l Expression<'a>> {
    list.arguments
        .iter()
        .map_while(|argument| match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                Some(positional.value)
            }
            _ => None,
        })
        .collect()
}

/// Exactly `N` positional arguments.
fn positional<'l, 'a, const N: usize>(
    list: &'l ArgumentList<'a>,
) -> Option<[&'l Expression<'a>; N]> {
    if list.arguments.len() != N {
        return None;
    }
    positional_list(list).try_into().ok()
}

/// The text of a string literal without interpolation, when P2R-49 accepts it.
fn string_literal(expression: &Expression<'_>) -> Option<String> {
    match expression {
        Expression::Literal(Literal::String(string)) => {
            let double_quoted = matches!(string.kind, LiteralStringKind::DoubleQuoted);
            expressions::literal_text(double_quoted, string.raw, string.value)
                .ok()
                .map(str::to_owned)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first line of each function in the store of a model `M` that uses `ops`.
    fn declared(ops: &[StoreOp]) -> Vec<String> {
        store_lines("M", "App\\Models\\M", &ops.iter().copied().collect())
            .into_iter()
            .filter(|line| line.starts_with("    pub fn "))
            .collect()
    }

    #[test]
    fn store_lines_declares_the_function_each_call_names() {
        for op in StoreOp::ALL {
            let (RExpr::Call(path, _), ty) = op.call("M", Vec::new()) else {
                panic!("{op:?} gives no call");
            };
            let function = path.strip_prefix("M::").unwrap();
            // A call that throws gives the value inside the `Result` (P2R-421).
            let ty = if op.entry().throws {
                format!("Result<{}, PhpException>", ty.owned())
            } else {
                ty.owned()
            };
            let declared = declared(&[op]);
            assert_eq!(declared.len(), 1, "{op:?}");
            assert!(
                declared[0].starts_with(&format!("    pub fn {function}(")),
                "{op:?}: {}",
                declared[0]
            );
            assert!(
                declared[0].ends_with(&format!(" -> {ty} {{")),
                "{op:?}: {}",
                declared[0]
            );
        }
    }

    #[test]
    fn store_lines_declares_the_functions_in_one_order() {
        let mut ops = StoreOp::ALL;
        ops.reverse();
        let functions: Vec<String> = declared(&ops)
            .iter()
            .map(|line| line["    pub fn ".len()..line.find('(').unwrap()].to_owned())
            .collect();
        assert_eq!(
            functions,
            [
                "store_create",
                "store_find",
                "store_first",
                "store_get",
                "store_all",
                "store_sole",
                "store_first_or_fail",
                "store_find_or_fail",
            ]
        );
    }

    /// The codebase of `source` as `find` sees it: scanned, not yet populated.
    fn scanned(source: &str) -> CodebaseMetadata {
        let file = File::new(
            Cow::Borrowed(b"test.php"),
            FileType::Host,
            None,
            Cow::Owned(source.as_bytes().to_vec()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let names = NameResolver::new(&arena).resolve(program);
        let mut codebase = CodebaseMetadata::new();
        codebase.extend(scan_program(
            &arena,
            &file,
            program,
            &names,
            PHPVersion::PHP85,
        ));
        codebase
    }

    fn names(classes: Vec<&ClassLikeMetadata>) -> Vec<String> {
        let mut names: Vec<String> = classes
            .iter()
            .map(|class| class.name.as_bytes().to_ascii_lowercase())
            .map(|name| String::from_utf8(name).unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn with_traits_reads_traits_of_traits_once() {
        let codebase = scanned(
            "<?php\ntrait A { use B; }\ntrait B { use A; use C; }\ntrait C {}\nclass M { use A; }\ntrait Unused {}\n",
        );
        assert_eq!(
            names(with_traits(&codebase, vec![b"m".to_vec()])),
            ["a", "b", "c", "m"]
        );
    }

    #[test]
    fn with_traits_skips_a_name_nothing_declares() {
        let codebase = scanned("<?php\nclass M { use Missing; }\n");
        assert_eq!(names(with_traits(&codebase, vec![b"m".to_vec()])), ["m"]);
    }

    /// Classifies the members of a model `Post` whose body is `body`, beside a stand-in
    /// `Model` that declares `save()`, and hands them with the source to `check`.
    fn classified(body: &str, check: impl FnOnce(&ModelMembers<'_, '_>, &str)) {
        let source = format!(
            "<?php\nnamespace Illuminate\\Database\\Eloquent {{\n    class Model {{ public function save() {{}} }}\n}}\nnamespace App {{\n    use Illuminate\\Database\\Eloquent\\Model;\n    use Illuminate\\Database\\Eloquent\\SoftDeletes;\n    class Post extends Model\n    {{\n{body}\n    }}\n}}\n"
        );
        let file = File::ephemeral(
            Cow::Borrowed(b"test.php"),
            Cow::Owned(source.as_bytes().to_vec()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let names = NameResolver::new(&arena).resolve(program);
        let class = program
            .statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Namespace(namespace) => Some(namespace.statements()),
                _ => None,
            })
            .flat_map(|statements| statements.iter())
            .find_map(|statement| match statement {
                Statement::Class(class) if class.name.value == b"Post" => Some(class),
                _ => None,
            })
            .expect("the class Post");
        let overridden = model_methods(&scanned(&source), class, &names);
        check(&model_members(class, &names, &overridden), &source);
    }

    fn text(source: &str, span: Span) -> &str {
        &source[span.start.offset as usize..span.end.offset as usize]
    }

    #[test]
    fn model_members_derive_the_table_from_the_class_name() {
        classified("", |members, _| {
            assert_eq!(members.table, "posts");
            assert!(members.casts.is_empty());
            assert!(members.timestamps);
            assert!(!members.soft_deletes);
            assert!(members.other.is_none());
        });
    }

    #[test]
    fn model_members_read_the_last_table() {
        classified(
            "protected $table = 'articles';\nprotected $table = 'entries';",
            |members, _| assert_eq!(members.table, "entries"),
        );
    }

    #[test]
    fn model_members_merge_the_casts_method_over_the_casts_property() {
        let property = "protected $casts = ['a' => 'int', 'b' => 'string'];";
        let method = "protected function casts(): array { return ['b' => 'bool']; }";
        classified(property, |members, _| {
            let expected = HashMap::from([
                ("a".to_owned(), Some(Kind::Int)),
                ("b".to_owned(), Some(Kind::Text)),
            ]);
            assert_eq!(members.casts, expected);
        });
        classified(method, |members, _| {
            let expected = HashMap::from([("b".to_owned(), Some(Kind::Bool))]);
            assert_eq!(members.casts, expected);
            assert!(members.kept.is_empty());
        });
        // casts() wins, also when it comes first.
        classified(&format!("{method}\n{property}"), |members, _| {
            let expected = HashMap::from([
                ("a".to_owned(), Some(Kind::Int)),
                ("b".to_owned(), Some(Kind::Bool)),
            ]);
            assert_eq!(members.casts, expected);
        });
    }

    #[test]
    fn model_members_read_timestamps_and_soft_deletes() {
        classified(
            "use SoftDeletes;\npublic $timestamps = false;",
            |members, _| {
                assert!(!members.timestamps);
                assert!(members.soft_deletes);
                assert!(members.other.is_none());
            },
        );
    }

    #[test]
    fn model_members_point_at_the_first_member_that_takes_the_struct_away() {
        for member in [
            "public function getNameAttribute() { return 'x'; }",
            "protected static function booted() {}",
            "public function save() {}",
        ] {
            classified(
                &format!("{member}\npublic function getTitleAttribute() {{ return 'y'; }}"),
                |members, source| {
                    assert_eq!(members.other.map(|span| text(source, span)), Some(member));
                },
            );
        }
    }

    #[test]
    fn model_members_keep_relation_methods_and_the_route_key() {
        classified(
            "public function save() {}\npublic function author() { return $this->belongsTo(Model::class); }\npublic function getRouteKeyName(): string { return 'slug'; }",
            |members, _| {
                let kept: Vec<(&[u8], bool)> = members
                    .kept
                    .iter()
                    .map(|(method, route_key)| (method.name.value, *route_key))
                    .collect();
                assert_eq!(
                    kept,
                    [(&b"author"[..], false), (&b"getRouteKeyName"[..], true)]
                );
            },
        );
    }

    #[test]
    fn model_members_span_the_gap_before_each_configuration_property() {
        classified(
            "/** The table. */\nprotected $table = 'posts';\npublic function author() { return $this->belongsTo(Model::class); }\n/** Dates. */\npublic $timestamps = false;\npublic $other = 1;",
            |members, source| {
                let gaps: Vec<&str> = members
                    .configuration
                    .iter()
                    .map(|span| text(source, *span).trim())
                    .collect();
                assert_eq!(gaps, ["/** The table. */", "/** Dates. */"]);
            },
        );
    }

    /// A migration file whose `up()` holds `up`, which starts on line 12.
    fn migration(shown: &str, up: &str) -> Migration {
        let source = format!(
            "<?php\n\nuse Illuminate\\Database\\Migrations\\Migration;\nuse Illuminate\\Database\\Schema\\Blueprint;\nuse Illuminate\\Support\\Facades\\DB;\nuse Illuminate\\Support\\Facades\\Schema;\n\nreturn new class extends Migration\n{{\n    public function up(): void\n    {{\n{up}\n    }}\n}};\n"
        );
        Migration {
            shown: shown.to_owned(),
            source: Some(source.into_bytes()),
        }
    }

    fn folded(migrations: &[Migration]) -> (Tables, Seeds) {
        fold(migrations, &HashMap::new())
    }

    /// Each column as `name kind`, with `?` when nullable, `=` when the database stores a
    /// default and `++` when it increments.
    fn columns(tables: &Tables, table: &str) -> Vec<String> {
        let Some(Table::Known(columns)) = tables.get(table) else {
            panic!("{table} is not known: {:?}", tables.get(table));
        };
        columns
            .iter()
            .map(|c| {
                format!(
                    "{} {:?}{}{}{}",
                    c.name,
                    c.kind,
                    if c.nullable { "?" } else { "" },
                    if c.default { "=" } else { "" },
                    if c.increments { "++" } else { "" }
                )
            })
            .collect()
    }

    fn unknown(tables: &Tables, table: &str) -> String {
        match tables.get(table) {
            Some(Table::Unknown(reason)) => reason.clone(),
            other => panic!("{table} is not unknown: {other:?}"),
        }
    }

    #[test]
    fn fold_reads_the_columns_a_create_declares() {
        let (tables, _) = folded(&[migration(
            "create_users.php",
            "Schema::create('users', function (Blueprint $table) {\n    $table->id();\n    $table->string('name');\n    $table->string('nickname')->nullable();\n    $table->integer('age')->default(0);\n    $table->boolean('active');\n    $table->timestamps();\n});",
        )]);
        assert_eq!(
            columns(&tables, "users"),
            [
                "id Int=++",
                "name Text",
                "nickname Text?",
                "age Int=",
                "active Untyped",
                "created_at Untyped?",
                "updated_at Untyped?",
            ]
        );
    }

    #[test]
    fn fold_applies_later_migrations_in_order() {
        let (tables, _) = folded(&[
            migration(
                "a.php",
                "Schema::create('posts', function (Blueprint $table) {\n    $table->id();\n    $table->string('title');\n    $table->text('body');\n});",
            ),
            migration(
                "b.php",
                "Schema::table('posts', function (Blueprint $table) {\n    $table->string('title')->nullable()->change();\n    $table->dropColumn('body');\n    $table->foreignId('user_id')->constrained()->nullable();\n});",
            ),
        ]);
        assert_eq!(
            columns(&tables, "posts"),
            ["id Int=++", "title Text?", "user_id Int"]
        );
    }

    #[test]
    fn fold_names_the_form_it_does_not_read() {
        let (tables, _) = folded(&[migration(
            "m.php",
            "Schema::create('items', function (Blueprint $table) {\n    $table->id();\n    $table->json('data');\n});",
        )]);
        assert_eq!(
            unknown(&tables, "items"),
            "m.php:14: a Blueprint method the tool does not read"
        );
    }

    #[test]
    fn fold_refuses_a_change_of_a_table_no_migration_creates() {
        let (tables, _) = folded(&[migration(
            "m.php",
            "Schema::table('ghosts', function (Blueprint $table) {\n    $table->string('name');\n});",
        )]);
        assert_eq!(
            unknown(&tables, "ghosts"),
            "m.php:12: Schema::table of a table that no migration creates"
        );
    }

    #[test]
    fn fold_makes_every_table_unknown_after_a_statement_it_does_not_read() {
        let (tables, _) = folded(&[
            migration(
                "a.php",
                "Schema::create('tags', function (Blueprint $table) {\n    $table->id();\n});",
            ),
            migration("b.php", "Schema::dropIfExists('tags');"),
        ]);
        assert_eq!(
            unknown(&tables, "tags"),
            "b.php:12: a statement other than Schema::create, Schema::table and a DB::table chain"
        );
    }

    #[test]
    fn fold_makes_every_table_unknown_after_a_file_it_cannot_read() {
        let unreadable = Migration {
            shown: "b.php".to_owned(),
            source: None,
        };
        let (tables, _) = folded(&[
            migration(
                "a.php",
                "Schema::create('tags', function (Blueprint $table) {\n    $table->id();\n});",
            ),
            unreadable,
        ]);
        assert_eq!(
            unknown(&tables, "tags"),
            "b.php: the file cannot be read as UTF-8"
        );
    }

    #[test]
    fn fold_creates_a_guarded_table_only_while_it_is_sure() {
        let guarded = "if (! Schema::hasTable('logs')) {\n    Schema::create('logs', function (Blueprint $table) {\n        $table->id();\n    });\n}";
        let (sure, _) = folded(&[migration("a.php", guarded)]);
        assert_eq!(columns(&sure, "logs"), ["id Int=++"]);
        let (unsure, _) = folded(&[
            migration("a.php", "Schema::dropIfExists('old');"),
            migration("b.php", guarded),
        ]);
        assert_eq!(
            unknown(&unsure, "logs"),
            "b.php:12: a hasTable guard after a form the tool does not read"
        );
    }

    #[test]
    fn fold_keeps_the_tables_of_a_migration_that_only_writes_rows() {
        let (tables, seeds) = folded(&[
            migration(
                "a.php",
                "Schema::create('roles', function (Blueprint $table) {\n    $table->id();\n    $table->string('name');\n});",
            ),
            migration("b.php", "DB::table('Roles')->insert(['name' => 'admin']);"),
        ]);
        assert_eq!(columns(&tables, "roles"), ["id Int=++", "name Text"]);
        assert!(seeds.tables.contains("roles"));
        assert!(!seeds.any);
    }
}
