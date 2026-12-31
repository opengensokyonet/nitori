//! Register columns and emit the disjoint row slots for each live path.

use proc_macro2::TokenStream;

use crate::composition::driver_crate::DriverCrate;
use quote::{format_ident, quote};

use super::{Model, kind, spelling, unique};

pub(super) fn facts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let column_count = model
        .nodes
        .iter()
        .map(|node| node.components.len())
        .sum::<usize>();
    let width = usize::BITS - column_count.leading_zeros();
    let mut indices =
        (0..column_count as u64).map(|i| crate::bits_with_width(i, width, &DriverCrate));
    let columns: Vec<Vec<_>> = model
        .nodes
        .iter()
        .map(|node| indices.by_ref().take(node.components.len()).collect())
        .collect();

    (0..model.nodes.len())
        .map(|index| {
            let lend_kind = kind(model, index);
            let row = row_slots(model, index, &columns[index]);
            let path = path_slots(model, index);
            let local = unique(
                model.nodes[index]
                    .components
                    .iter()
                    .zip(&columns[index])
                    .map(|(field, column)| (spelling(field.ty), (field.ty, column))),
            )
            .map(|(ty, column)| {
                quote! {
                    impl<#decl_trail> __nitori_lending::LocalField<__nitori_lending::Fact<(#lend_kind, #ty)>> for #q #where_clause {
                        type Column = #column;
                    }
                }
            });
            let visible = unique(model.chain(index).flat_map(|owner| {
                let kind = kind(model, owner);
                model.nodes[owner]
                    .components
                    .iter()
                    .zip(&columns[owner])
                    .map(move |(field, column)| (spelling(field.ty), (field.ty, kind, column)))
            }))
            .map(|(ty, owner, column)| {
                quote! {
                    impl<#decl_trail> __nitori_lending::VisibleField<__nitori_lending::Fact<(#lend_kind, #ty)>> for #q #where_clause {
                        type Owner = #owner;
                        type Column = #column;
                    }
                }
            });
            quote!(#row #path #(#local)* #(#visible)*)
        })
        .collect()
}

fn row_slots(model: &Model<'_>, index: usize, columns: &[TokenStream]) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let decl_lead = model.composition.impl_decl_lead();
    let args_lead = model.composition.type_args_lead();
    let where_clause = model.composition.where_clause();
    let gen_end = model.composition.gen_end();
    let kind = kind(model, index);
    let visibility = &model.nodes[0].view.visibility;
    let row = format_ident!("__NitoriExternalRow{index}");
    let fields = model.nodes[index]
        .components
        .iter()
        .map(|component| &component.field);
    let names = fields.clone();
    let types = model.nodes[index]
        .components
        .iter()
        .map(|component| component.ty);
    let projections =
        fields
            .clone()
            .zip(types.clone())
            .zip(columns)
            .enumerate().map(|(slot, ((field, ty), column))| {
                quote! {
                    impl<#decl_trail> __nitori_lending::SlotAt<__nitori_lending::Fact<(#kind, #column, #ty)>> for #q #where_clause {
                        #[inline]
                        fn waker(row: &Self::Row<'_>) -> __nitori_need::ComponentWaker {
                            row._source.component_at(#slot)
                        }
                        #[inline]
                        fn slot<'s, 'a>(
                            row: &'s mut Self::Row<'a>,
                        ) -> &'s mut __nitori_lending::Slot<'a, #ty> {
                            &mut row.#field
                        }
                    }
                }
            });
    quote! {
        #[doc(hidden)]
        #visibility struct #row<'a #decl_lead> #where_clause {
            #(#fields: __nitori_lending::Slot<'a, #types>,)*
            _source: __nitori_driver::WakerSource,
            _lifetime: ::core::marker::PhantomData<(&'a (), fn() -> #gen_end)>,
        }

        impl<#decl_trail> __nitori_lending::RowSlots<__nitori_lending::Fact<#kind>> for #q #where_clause {
            type Row<'a> = #row<'a #args_lead>;

            #[inline]
            fn split(
                _source: __nitori_driver::WakerSource,
                _data: &mut <#kind as __nitori_structure::KindFor<__nitori_call::PartsOf<Self>>>::Data,
            ) -> Self::Row<'_> {
                #row {
                    #(#names: __nitori_lending::Slot::exclusive(&mut _data.#names),)*
                    _source,
                    _lifetime: ::core::marker::PhantomData,
                }
            }
        }

        #(#projections)*
    }
}

fn path_slots(model: &Model<'_>, index: usize) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let decl_lead = model.composition.impl_decl_lead();
    let args_lead = model.composition.type_args_lead();
    let where_clause = model.composition.where_clause();
    let root = &model.composition.root;
    let lend_kind = kind(model, index);
    let visibility = &model.nodes[0].view.visibility;
    let path = format_ident!("__NitoriExternalPath{index}");
    let rows: Vec<_> = model
        .chain(index)
        .rev()
        .map(|i| (format_ident!("row_{i}"), kind(model, i)))
        .collect();
    let fields = rows.iter().map(|(field, _)| field);
    let declarations = rows.iter().map(|(field, owner)| {
        quote! {
            #field: <#q as __nitori_lending::RowSlots<__nitori_lending::Fact<#owner>>>::Row<'a>,
        }
    });
    let projections = rows.iter().map(|(field, owner)| {
        quote! {
            impl<#decl_trail> __nitori_lending::PathRow<__nitori_lending::Fact<(#lend_kind, #owner)>> for #q #where_clause {
                #[inline]
                fn row<'s, 'a>(path: &'s mut Self::Path<'a>) -> &'s mut Self::Row<'a> {
                    &mut path.#field
                }
            }
        }
    });
    let steps = rows.windows(2).map(|edge| {
        let (field, parent) = &edge[0];
        let child = edge[1].1;
        quote! {
            let step = __nitori_driver::expect_live_plan::<#lend_kind, #q, _>(
                __nitori_driver::operation_step::<#parent, #child, _, _>(node, address, false),
                "external lending path",
            );
            let #field = <#q as __nitori_lending::RowSlots<__nitori_lending::Fact<#parent>>>::split(step.source, step.data);
            let (node, address) = (step.child, step.below);
        }
    });
    let (last, _) = rows.last().expect("the path includes the lend point");
    quote! {
        #[doc(hidden)]
        #visibility struct #path<'a #decl_lead> #where_clause {
            #(#declarations)*
        }

        impl<#decl_trail> __nitori_lending::PathSlots<__nitori_lending::Fact<#lend_kind>> for #q #where_clause {
            type Path<'a> = #path<'a #args_lead>;

            #[inline]
            fn split_path(
                root: __nitori_call::RootMut<'_, Self>,
                address: __nitori_structure::Address<#root>,
            ) -> Self::Path<'_> {
                let node = root.into_parts();
                #(#steps)*
                debug_assert!(address.below_here().is_none());
                let #last = <#q as __nitori_lending::RowSlots<__nitori_lending::Fact<#lend_kind>>>::split(__nitori_driver::waker_source(&node), node.data);
                #path { #(#fields,)* }
            }
        }

        #(#projections)*
    }
}
