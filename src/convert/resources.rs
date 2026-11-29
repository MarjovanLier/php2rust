//! An app's JSON resources, their collections and the answers they give (P2R-719).

use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use super::members::{MemberForm, ModifierKind};
use crate::printer::{self, RExpr};
use crate::types::{self, RustType};

const RESOURCE: &str = "a JSON resource converts only as one public toArray() that returns an array of the model's fields and counts of its relations (P2R-719)";
const RESOURCE_USE: &str = "a JSON resource is used only as R::collection(..), (new R(..))->response()->setStatusCode(..) or the return of new R(..) of a bound model (P2R-719)";

/// The lowercase name of Laravel's JSON resource.
const JSON_RESOURCE: &[u8] = b"illuminate\\http\\resources\\json\\jsonresource";

/// A JSON resource: the class index of its model and, by key, the Rust of each value of its
/// `toArray()`, which reads `resource` (P2R-719).
#[derive(Clone, Debug)]
pub(super) struct Resource {
    pub(super) model: usize,
    pub(super) entries: Vec<(String, String)>,
}

/// The name a method call or property read selects.
fn selected<'a>(selector: &ClassLikeMemberSelector<'a>) -> Option<&'a [u8]> {
    match selector {
        ClassLikeMemberSelector::Identifier(name) => Some(name.value),
        _ => None,
    }
}

/// True for `$this`.
fn this(expression: &Expression<'_>) -> bool {
    matches!(unparenthesized(expression), Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
}

/// The positional arguments of a call without `...`, or `None`.
fn positional<'e, 'a>(list: &'e ArgumentList<'a>) -> Option<Vec<&'e Expression<'a>>> {
    list.arguments
        .iter()
        .map(|argument| match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                Some(positional.value)
            }
            _ => None,
        })
        .collect()
}

/// The text of a string literal that PHP keeps as a string key, not digits alone.
fn string_key(expression: &Expression<'_>) -> Option<String> {
    let Expression::Literal(Literal::String(string)) = unparenthesized(expression) else {
        return None;
    };
    let text = std::str::from_utf8(string.value?).ok()?;
    let digits = text.strip_prefix('-').unwrap_or(text);
    let int = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    (!int).then(|| text.to_owned())
}

impl Converter<'_> {
    /// True when the class extends Laravel's `JsonResource` in an app (P2R-719).
    pub(super) fn is_resource(&self, declaration: &Class<'_>) -> bool {
        self.app
            && declaration.extends.as_ref().is_some_and(|extends| {
                extends.types.len() == 1
                    && extends
                        .types
                        .iter()
                        .all(|parent| self.identifier_key(parent) == JSON_RESOURCE)
            })
    }

    /// The resource of a JSON resource class, or `None` after its first token outside the
    /// form of P2R-719.
    pub(super) fn resource(&mut self, declaration: &Class<'_>, key: &[u8]) -> Option<Resource> {
        match self.read_resource(declaration, key) {
            Ok(resource) => Some(resource),
            Err(span) => {
                self.refuse(&span, RESOURCE);
                None
            }
        }
    }

    fn read_resource(&self, declaration: &Class<'_>, key: &[u8]) -> Result<Resource, Span> {
        if let Some(list) = declaration.attribute_lists.iter().next() {
            return Err(list.span());
        }
        if let Some(modifier) = declaration
            .modifiers
            .iter()
            .find(|modifier| !matches!(modifier, Modifier::Final(_)))
        {
            return Err(modifier.span());
        }
        if let Some(implements) = &declaration.implements {
            return Err(implements.span());
        }
        // The one model of its `@mixin`, which Mago reads from the docblock.
        let mixins = self
            .codebase
            .get_class_like(key)
            .map(|class| class.mixins.clone())
            .unwrap_or_default();
        let model = match mixins.as_slice() {
            [mixin] => match types::rust_type(&mixin.type_union, &self.type_names) {
                Ok(RustType::Class(name)) => self.class_named(&name),
                _ => None,
            },
            _ => None,
        };
        let model = model
            .filter(|&index| self.stored_model(index))
            .ok_or(declaration.name.span)?;
        let members: Vec<&ClassLikeMember<'_>> = declaration.members.iter().collect();
        let [ClassLikeMember::Method(method)] = members.as_slice() else {
            return Err(members
                .get(1)
                .map_or(declaration.name.span, |member| member.span()));
        };
        let form = MemberForm::of_method(method, self.analysed(method).resolved);
        let request = method.parameter_list.parameters.iter().next();
        let fits = method.name.value == b"toArray"
            && form.attribute_groups.is_empty()
            && form.only(ModifierKind::Public)
            && form.parameters == 1
            && !form.by_reference
            && request.is_some_and(|parameter| {
                parameter.default_value.is_none()
                    && parameter.ellipsis.is_none()
                    && parameter.ampersand.is_none()
                    && parameter.modifiers.is_empty()
                    && parameter.attribute_lists.is_empty()
                    && matches!(&parameter.hint, Some(Hint::Identifier(identifier))
                        if self.identifier_key(identifier) == b"illuminate\\http\\request")
            })
            && matches!(
                method.return_type_hint.as_ref().map(|hint| &hint.hint),
                Some(Hint::Array(_))
            );
        if !fits {
            return Err(method.span());
        }
        let MethodBody::Concrete(block) = &method.body else {
            return Err(method.span());
        };
        let [
            Statement::Return(Return {
                value: Some(value), ..
            }),
        ] = block.statements.as_slice()
        else {
            return Err(block.span());
        };
        let Expression::Array(array) = unparenthesized(value) else {
            return Err(value.span());
        };
        let mut entries: Vec<(String, String)> = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                return Err(element.span());
            };
            let key = string_key(pair.key)
                .filter(|key| entries.iter().all(|(other, _)| other != key))
                .ok_or(pair.key.span())?;
            let value = self
                .resource_value(pair.value, model)
                .ok_or(pair.value.span())?;
            entries.push((key, value));
        }
        Ok(Resource { model, entries })
    }

    /// True for a model of the app with the SQLite store (P2R-704).
    fn stored_model(&self, index: usize) -> bool {
        let class = &self.classes[index];
        class.model
            && self
                .models
                .iter()
                .any(|model| model.key == class.key && model.store.is_ok() && model.fields.is_ok())
    }

    /// The Rust of a value of `toArray()`: a field of the model, or a count of one of its
    /// relations (P2R-719).
    fn resource_value(&self, value: &Expression<'_>, model: usize) -> Option<String> {
        let json = |inner: String| format!("crate::php2rust::http::Json::from({inner})");
        match unparenthesized(value) {
            Expression::Access(Access::Property(access)) if this(access.object) => {
                let name = selected(&access.property)?;
                let field = self.classes[model]
                    .fields
                    .iter()
                    .find(|field| field.php_name == name)?;
                Some(json(format!("resource.{}.clone()", field.rust_name)))
            }
            Expression::Call(Call::Method(count))
                if selected(&count.method) == Some(b"count")
                    && count.argument_list.arguments.is_empty() =>
            {
                let (relation, test) = match unparenthesized(count.object) {
                    Expression::Call(Call::Method(test))
                        if selected(&test.method) == Some(b"where") =>
                    {
                        (unparenthesized(test.object), Some(&test.argument_list))
                    }
                    other => (other, None),
                };
                let Expression::Call(Call::Method(relation)) = relation else {
                    return None;
                };
                if !this(relation.object) || !relation.argument_list.arguments.is_empty() {
                    return None;
                }
                let (table, key) = self.has_many_of(model, selected(&relation.method)?)?;
                let mut sql = format!(
                    "select count(*) as aggregate from \"{table}\" where \"{table}\".\"{key}\" = ?1 and \"{table}\".\"{key}\" is not null"
                );
                let mut bound = vec!["resource.id".to_owned()];
                if let Some(test) = test {
                    let arguments = positional(test)?;
                    let [column, literal] = arguments.as_slice() else {
                        return None;
                    };
                    let column = string_key(column).filter(|column| {
                        column
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                    })?;
                    let literal = match unparenthesized(literal) {
                        Expression::Literal(Literal::True(_)) => "true".to_owned(),
                        Expression::Literal(Literal::False(_)) => "false".to_owned(),
                        Expression::Literal(Literal::Integer(integer)) => {
                            format!("{}_i64", integer.value?)
                        }
                        Expression::Literal(Literal::String(string)) => {
                            printer::quote(std::str::from_utf8(string.value?).ok()?)
                        }
                        _ => return None,
                    };
                    sql.push_str(&format!(" and \"{column}\" = ?2"));
                    bound.push(literal);
                }
                Some(json(format!(
                    "crate::php2rust::database::count({}, ::rusqlite::params![{}])",
                    printer::quote(&sql),
                    bound.join(", ")
                )))
            }
            _ => None,
        }
    }

    /// The table and foreign key of the relation `name` of the model at `index`, when it is
    /// a `hasMany` of P2R-718 of a model with the SQLite store.
    fn has_many_of(&self, index: usize, name: &[u8]) -> Option<(String, String)> {
        let lower = name.to_ascii_lowercase();
        let model = self
            .models
            .iter()
            .find(|model| model.key == self.classes[index].key)?;
        if !matches!(model.relations.get(&lower), Some(Ok(()))) {
            return None;
        }
        let related = model.has_many.get(&lower)?;
        let table = self
            .models
            .iter()
            .find(|found| &found.key == related)?
            .store
            .as_ref()
            .ok()?
            .table
            .clone();
        Some((table, super::models::foreign_key(&model.name)))
    }

    /// The text of a JSON resource's class: a unit struct whose `data` gives the object of
    /// its `toArray()` (P2R-719).
    pub(super) fn resource_item(&self, index: usize) -> Vec<String> {
        let class = &self.classes[index];
        let Some(resource) = &class.resource else {
            return Vec::new();
        };
        let model = self.rust_path(resource.model).unwrap_or_default();
        let name = &class.rust_name;
        let mut lines = vec![
            "/// A JSON resource, whose `data` is the object of its `toArray()` (P2R-719)."
                .to_owned(),
            format!("pub struct {name};"),
            String::new(),
            format!("impl {name} {{"),
            format!("    pub fn data(resource: &{model}) -> crate::php2rust::http::Json {{"),
            "        crate::php2rust::http::Json::Object(vec![".to_owned(),
        ];
        for (key, value) in &resource.entries {
            lines.push(format!(
                "            ({}.to_owned(), {value}),",
                printer::quote(key)
            ));
        }
        lines.extend(["        ])".to_owned(), "    }".to_owned(), "}".to_owned()]);
        lines
    }

    /// The answer `{"data": ..}` with `status` of the data `data`.
    fn resource_answer(status: u64, data: String) -> RExpr {
        RExpr::Raw(format!(
            "crate::php2rust::http::json_object({status}, [(\"data\", {data})])"
        ))
    }

    /// `R::collection(<collection of the model>)` (P2R-719); any other static call on `R`
    /// stops.
    pub(super) fn resource_static(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
        index: usize,
    ) -> Option<(RExpr, Option<RustType>)> {
        let model = self.classes[index]
            .resource
            .as_ref()
            .map(|resource| resource.model);
        let arguments = positional(&call.argument_list);
        let collection =
            selected(&call.method).is_some_and(|name| name.eq_ignore_ascii_case(b"collection"));
        let (Some(model), true, Some([argument])) = (model, collection, arguments.as_deref())
        else {
            self.refuse_expression(node, RESOURCE_USE);
            return None;
        };
        let (rows, ty) = self.expression(argument)?;
        let element = match &ty {
            RustType::Collection(element) | RustType::Vec(element) => element.as_ref().clone(),
            _ => {
                self.refuse_expression(node, RESOURCE_USE);
                return None;
            }
        };
        if element != RustType::Class(self.classes[model].rust_name.clone()) {
            self.refuse_expression(node, RESOURCE_USE);
            return None;
        }
        let path = self.rust_path(index)?;
        let rows = printer::expr(&rows, false);
        let data =
            format!("crate::php2rust::http::Json::List({rows}.iter().map({path}::data).collect())");
        Some((Self::resource_answer(200, data), Some(RustType::Response)))
    }

    /// `(new R(<model>))->response()->setStatusCode(<200 or 201>)` (P2R-719); `None` when
    /// `call` is no such chain.
    pub(super) fn resource_response(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if selected(&call.method) != Some(b"setStatusCode") {
            return None;
        }
        let Expression::Call(Call::Method(response)) = unparenthesized(call.object) else {
            return None;
        };
        if selected(&response.method) != Some(b"response")
            || !response.argument_list.arguments.is_empty()
        {
            return None;
        }
        let Expression::Instantiation(new) = unparenthesized(response.object) else {
            return None;
        };
        let index = self.resource_class(new.class)?;
        let status = match positional(&call.argument_list).as_deref() {
            Some([Expression::Literal(Literal::Integer(status))]) => status.value,
            _ => None,
        };
        let Some(status @ (200 | 201)) = status else {
            self.refuse_expression(node, RESOURCE_USE);
            return Some(None);
        };
        Some(self.resource_new(new, node, index, status))
    }

    /// The class index of the JSON resource `class` names, if it is one.
    fn resource_class(&self, class: &Expression<'_>) -> Option<usize> {
        let key = self.class_key(class)?;
        self.classes
            .iter()
            .position(|found| found.key == key && found.resource.is_some())
    }

    /// `new R(<model>)` with `status`.
    fn resource_new(
        &mut self,
        new: &Instantiation<'_>,
        node: &Expression<'_>,
        index: usize,
        status: u64,
    ) -> Option<(RExpr, Option<RustType>)> {
        let model = self.classes[index].resource.as_ref()?.model;
        let arguments = new.argument_list.as_ref().and_then(positional);
        let Some([argument]) = arguments.as_deref() else {
            self.refuse_expression(node, RESOURCE_USE);
            return None;
        };
        let (value, ty) = self.expression(argument)?;
        if ty != RustType::Class(self.classes[model].rust_name.clone()) {
            self.refuse_expression(node, RESOURCE_USE);
            return None;
        }
        let value = printer::expr(&self.borrowed(value, &ty), false);
        let path = self.rust_path(index)?;
        let data = format!("{path}::data({value})");
        Some((
            Self::resource_answer(status, data),
            Some(RustType::Response),
        ))
    }

    /// `new R($<parameter>)` as the whole body of a route's controller method, of a model the
    /// route binds, with the status 200; any other `new R(..)` stops (P2R-719).
    pub(super) fn resource_instantiation(
        &mut self,
        new: &Instantiation<'_>,
        node: &Expression<'_>,
        index: usize,
    ) -> Option<(RExpr, RustType)> {
        let sole = self.sole_return == Some(new.span());
        let route = self.current_method.is_some_and(|(class, at)| {
            let key = &self.classes[class].key;
            let name = &self.classes[class].methods[at].php_name;
            self.route_methods
                .iter()
                .any(|(route_class, method)| route_class == key && method == name)
        });
        let parameter = new
            .argument_list
            .as_ref()
            .and_then(positional)
            .and_then(|arguments| match arguments.as_slice() {
                [Expression::Variable(Variable::Direct(variable))] => Some(variable.name),
                _ => None,
            })
            .zip(self.current_method)
            .is_some_and(|(name, (class, at))| {
                self.classes[class].methods[at]
                    .signature
                    .parameters
                    .iter()
                    .any(|parameter| {
                        parameter.php_name == name.strip_prefix(b"$").unwrap_or(name)
                            && matches!(parameter.ty, RustType::Class(_))
                    })
            });
        if !(sole && route && parameter) {
            self.refuse_expression(node, RESOURCE_USE);
            return None;
        }
        self.resource_new(new, node, index, 200)
            .map(|(answer, ty)| (answer, ty.unwrap_or(RustType::Response)))
    }
}
