//! A constructor borrows from the live tree at its parent. Only the key
//! comes from the address of the child that has yet to enter the tree.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Error, Result, Type};

use super::{
    Answers, Model, Needs, Projection, emit, fixed, request_kind,
    resolve::{Plan, Selection, list_type, within},
};
use crate::composition::{
    driver_crate::DriverCrate,
    list_value,
    needs::{diagnostic, diagnostic_span, items, type_word},
};

/// Consecutive flat constructors share one parent view. A tree loan
/// reborrows the root, ending that view before the loan starts.
#[derive(Default)]
enum Parent {
    #[default]
    Unused,
    View,
    Tree,
}

#[derive(Default)]
pub(in crate::composition) struct Loans {
    pub(in crate::composition) uses_key: bool,
    parent: Parent,
}

impl Loans {
    pub(in crate::composition) fn borrows_parent(&self) -> bool {
        !matches!(self.parent, Parent::Unused)
    }

    pub(in crate::composition) fn project(
        &mut self,
        model: &Model<'_>,
        answers: &Answers,
        child: usize,
        needs: &Needs,
        statements: &mut Vec<TokenStream>,
    ) -> Result<Projection> {
        let parent = model.nodes[child].parent;
        if let Some(parent) = parent
            && needs
                .items
                .iter()
                .any(|need| type_word(&need.resolved).is_ok_and(|(word, _)| word == "Under"))
        {
            self.parent = Parent::Tree;
            return tree(model, answers, child, parent, needs, &mut self.uses_key);
        }

        let flat = needs.build(model, child)?;
        self.uses_key |= flat.uses_key;
        statements.extend(flat.checks);
        if flat.borrows_parent
            && !matches!(self.parent, Parent::View)
            && let Some(parent) = parent
        {
            let parent = &model.nodes[parent].view.kind;
            let q = &model.composition.target;
            statements.push(quote! {
                let build_view = <#q as #DriverCrate::driver::OperationView<#parent>>::view(
                    _root.reborrow(), &parent_address, _context,
                )?;
            });
            self.parent = Parent::View;
        }
        let values = list_value(flat.values);
        Ok(Projection {
            position: quote!(#DriverCrate::need::EmptyPos),
            body: quote!(#DriverCrate::need::LoanValues::into_view(#values)),
        })
    }
}

fn tree(
    model: &Model<'_>,
    answers: &Answers,
    child: usize,
    parent: usize,
    needs: &Needs,
    uses_key: &mut bool,
) -> Result<Projection> {
    let mut plan = Plan::empty(answers, &[], Some(child));
    for (index, need) in needs.items.iter().enumerate() {
        let mut select = || {
            let (word, args) = type_word(&need.resolved)?;
            match (word.as_str(), args.as_slice()) {
                ("OwnKey", [ty]) => {
                    Needs::check_new_key(model, child, ty)?;
                    *uses_key = true;
                    return Ok(Selection::NewKey);
                }
                ("Under", [_, inner]) => check_member(inner)?,
                // The constructor's module can name these arguments with
                // private aliases. Infer them from the context, then let
                // Build::build check the declared view against the values.
                ("Clock", [_]) => return Ok(Selection::Clock(quote!(_))),
                ("Wakes", [_]) => return Ok(Selection::Wakes(quote!(_))),
                ("Mut" | "Ref" | "WakerOf", [_]) | ("FromPart", [_, _]) => {}
                ("Requests", [target])
                    if request_kind(model, target)
                        .is_some_and(|kind| within(model, parent, kind)) => {}
                _ => {
                    return Err(Error::new_spanned(
                        &need.resolved,
                        "expected a parent field, OwnKey or Under in BuildNeeds",
                    ));
                }
            }
            let selection = plan.resolve(
                model,
                parent,
                &need.resolved,
                &[],
                None,
                &needs.item_type(index),
            )?;
            if let Selection::Under { anchor, member, .. } = &selection {
                plan.checks
                    .push(check_optional(model, *anchor, *member, &need.declared));
            }
            Ok(selection)
        };
        let selected = select().map_err(|error| diagnostic(&need.declared, error))?;
        plan.needs.push(selected);
    }
    let position = emit::top_position(model, &plan.needs, needs.list);
    // The parent address fixes the main path, and the storage checks fix
    // every other edge. Split all selected rows in a single descent.
    let body = fixed::projection(model, parent, &plan);
    let checks = plan.checks;
    Ok(Projection {
        position,
        body: quote!({
            #(#checks)*
            let root = _root.reborrow();
            let at = &parent_address;
            let context = &mut *_context;
            #body
        }?),
    })
}

fn check_member(ty: &Type) -> Result<()> {
    if list_type(ty) {
        for item in items(ty)? {
            check_member(&item)?;
        }
        return Ok(());
    }
    let (word, args) = type_word(ty)?;
    match (word.as_str(), args.as_slice()) {
        ("Mut" | "Ref", [_]) => Ok(()),
        ("FromPart", [_, inner]) => check_member(inner),
        _ => Err(Error::new_spanned(
            ty,
            "Under in BuildNeeds borrows only Ref or Mut components",
        )),
    }
}

// A view need not expose a keyed edge's key. Prove the shape from the
// actual storage types, including intermediate edges.
fn check_optional(model: &Model<'_>, anchor: usize, member: usize, declared: &Type) -> TokenStream {
    let path = emit::member_route(model, anchor, member);
    let span = diagnostic_span(declared);
    model.composition.wrap_check(span, quote_spanned! {span=>
        fn require_at_most_one<R: #DriverCrate::need::MemberRoute<Shape = #DriverCrate::need::Optional>>() {}
        require_at_most_one::<#path>();
    })
}
