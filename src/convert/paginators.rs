//! Laravel's `LengthAwarePaginator` in a site: a store chain's `paginate()`, its items in
//! a view, and its links through the site's own pagination view (P2R-798).

use mago_span::HasSpan;
use mago_syntax::cst::*;

use super::Converter;
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// The problem of any use of a paginator outside section 82's forms (P2R-798).
pub(super) const PAGINATOR_USE: &str = "a paginator converts only in a foreach without a key, in hasPages() and in links() without arguments, and its links only in hasPages(), onFirstPage(), hasMorePages(), currentPage(), previousPageUrl() and nextPageUrl() (P2R-798)";

/// The function of the site's own `resources/views/vendor/pagination/tailwind.blade.php`.
const PAGINATION_VIEW: &[u8] = b"bladeviews\\view_vendor_pagination_tailwind";

impl Converter<'_> {
    /// A method of a paginator, or of the links that the pagination view reads, each without
    /// arguments (P2R-798).
    pub(super) fn paginator_method(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
        object: RExpr,
        ty: &RustType,
    ) -> Option<(RExpr, RustType)> {
        let name = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
            _ => Vec::new(),
        };
        if !call.argument_list.arguments.is_empty() {
            self.refuse_expression(node, PAGINATOR_USE);
            return None;
        }
        let object = printer::expr(&object, true);
        let read = |links: &str, method: &str| RExpr::Raw(format!("{links}.{method}()"));
        let paginator_links = format!("{object}.links");
        let found = match (ty, name.as_slice()) {
            (RustType::Paginator(_), b"haspages") => {
                (read(&paginator_links, "has_pages"), RustType::Bool)
            }
            (RustType::Paginator(_), b"links") => return self.links_call(node, &object),
            (RustType::PageLinks, b"haspages") => (read(&object, "has_pages"), RustType::Bool),
            (RustType::PageLinks, b"onfirstpage") => {
                (read(&object, "on_first_page"), RustType::Bool)
            }
            (RustType::PageLinks, b"hasmorepages") => {
                (read(&object, "has_more_pages"), RustType::Bool)
            }
            (RustType::PageLinks, b"currentpage") => (read(&object, "current_page"), RustType::I64),
            (RustType::PageLinks, b"previouspageurl") => (
                read(&object, "previous_page_url"),
                RustType::Option(Box::new(RustType::String)),
            ),
            (RustType::PageLinks, b"nextpageurl") => (
                read(&object, "next_page_url"),
                RustType::Option(Box::new(RustType::String)),
            ),
            _ => {
                self.refuse(node, PAGINATOR_USE);
                return None;
            }
        };
        Some(found)
    }

    /// `$p->links()`: the site's own pagination view, rendered with the paginator's links and
    /// the elements of Laravel's `UrlWindow` (P2R-798).
    fn links_call(&mut self, node: &Expression<'_>, object: &str) -> Option<(RExpr, RustType)> {
        if !self.functions.contains_key(PAGINATION_VIEW) {
            self.refuse(
                node,
                "links() converts only where the site has its own resources/views/vendor/pagination/tailwind.blade.php, because Laravel's own view uses forms the tool does not convert (P2R-798)",
            );
            return None;
        }
        // A view takes the request it answers first (P2R-763).
        self.read_named(b"request", node.span());
        // The union of the view's `$elements` (P2R-797), as the lowering declares it.
        Some((
            RExpr::Raw(format!(
                "crate::blade_views::view_vendor_pagination_tailwind(request, &{object}.links, &{object}.links.elements(MapOrString::String, |pages| MapOrString::Map(pages.into_iter().collect())))"
            )),
            RustType::String,
        ))
    }

    /// True for `$p->links()` on a paginator, which `{{ }}` writes as it is, because it is
    /// Laravel's `Htmlable` (P2R-798).
    pub(super) fn links_read(&self, expression: &Expression<'_>) -> bool {
        let Expression::Call(Call::Method(call)) = super::lists::unparenthesized(expression) else {
            return false;
        };
        matches!(&call.method, ClassLikeMemberSelector::Identifier(name)
            if name.value.eq_ignore_ascii_case(b"links"))
            && self
                .expression_type(call.object)
                .and_then(|union| crate::types::rust_type(union, &self.type_names).ok())
                .is_some_and(|ty| matches!(ty, RustType::Paginator(_)))
    }
}
