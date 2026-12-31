//! Emit membership facts and the concrete loans through child stores.

use crate::composition::driver_crate::DriverCrate;

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Type;

use super::{Model, kind, spelling, unique};
use crate::composition::advanced::{children, edge_storage, member_route, route_type};

pub(super) fn facts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let locals: Vec<Vec<_>> = model
        .nodes
        .iter()
        .map(|node| unique(node.components.iter().map(|c| (spelling(c.ty), c.ty))).collect())
        .collect();
    let count = model.nodes.len();

    (0..count)
        .map(|anchor| {
            let anchor_kind = kind(model, anchor);
            let node_at = node_at(model, anchor);
            let descendants: BTreeSet<_> = (anchor..count)
                .filter(|&member| model.chain(member).any(|kind| kind == anchor))
                .collect();
            let descendant_mask = mask(count, |i| descendants.contains(&i));
            let single = mask(count, |i| anchor == i);

            let mut candidates = BTreeMap::<_, (&Type, BTreeSet<usize>)>::new();
            for &member in &descendants {
                for &ty in &locals[member] {
                    candidates
                        .entry(spelling(ty))
                        .or_insert_with(|| (ty, BTreeSet::new()))
                        .1
                        .insert(member);
                }
            }
            let candidates = candidates.into_values().map(|(ty, kinds)| {
                let mask = mask(count, |i| kinds.contains(&i));
                quote! {
                    impl<#decl_trail> __nitori_lending::MemberCandidates<__nitori_lending::Fact<(#anchor_kind, #ty)>> for #q #where_clause {
                        type Mask = #mask;
                    }
                }
            });
            let routes = descendants
                .iter()
                .map(|&member| route(model, anchor, member));
            let edges = children(model, anchor).map(|child| child_path(model, anchor, child));
            let child_components = children(model, anchor).flat_map(|child| {
                let types: BTreeMap<_, _> = model.nodes[child]
                    .components
                    .iter()
                    .map(|c| (spelling(c.ty), c.ty))
                    .collect();
                types
                    .into_iter()
                    .map(move |(name, ty)| (name, (ty, kind(model, child))))
            });
            let direct_children = unique(child_components).map(|(ty, child_kind)| {
                quote! {
                    impl<#decl_trail> __nitori_lending::DirectChild<__nitori_lending::Fact<(#anchor_kind, #ty)>> for #q #where_clause {
                        type Kind = #child_kind;
                    }
                }
            });

            quote! {
                #node_at

                impl<#decl_trail> __nitori_lending::Descendants<__nitori_lending::Fact<#anchor_kind>> for #q #where_clause {
                    type Mask = #descendant_mask;
                }

                impl<#decl_trail> __nitori_lending::UniqueMember<__nitori_lending::Fact<#single>> for #q #where_clause {
                    type Kind = #anchor_kind;
                }

                #(#routes)*
                #(#candidates)*
                #(#edges)*
                #(#direct_children)*
            }
        })
        .collect()
}

fn mask(count: usize, contains: impl Fn(usize) -> bool) -> TokenStream {
    (0..count)
        .rev()
        .fold(quote!(#DriverCrate::id::BNil), |tail, i| {
            let bit = if contains(i) { quote!(B1) } else { quote!(B0) };
            quote!(#DriverCrate::id::BCons<#DriverCrate::id::#bit, #tail>)
        })
}

fn node_at(model: &Model<'_>, index: usize) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let root = &model.composition.root;
    let route = route_type(model, 0, index);
    let anchor = kind(model, index);
    let kinds: Vec<_> = model.chain(index).rev().map(|i| kind(model, i)).collect();
    let mutable = kinds.windows(2).map(|edge| {
        let [parent, child] = [edge[0], edge[1]];
        quote! {
            let step = __nitori_driver::expect_live_plan::<#anchor, #q, _>(
                __nitori_driver::operation_step::<#parent, #child, _, _>(node, _address, false),
                "external lending ancestor",
            );
            let (node, _address) = (step.child, step.below);
        }
    });
    let shared = kinds.windows(2).map(|edge| {
        let [parent, child] = [edge[0], edge[1]];
        quote! {
            let (handle, _address) = __nitori_driver::expect_live_plan::<#anchor, #q, _>(
                __nitori_driver::child_address::<#parent, #child, _>(&_address),
                "external lending ancestor",
            );
            let node = __nitori_driver::expect_live_plan::<#anchor, #q, _>(
                __nitori_driver::child_storage_ref::<#parent, #child, _, _>(node).get(handle),
                "external lending ancestor",
            );
        }
    });
    let key_route = kinds.windows(2).map(|edge| {
        let [parent, child] = [edge[0], edge[1]];
        quote! {
            let step = __nitori_driver::expect_live_plan::<#anchor, #q, _>(
                __nitori_driver::child_key_step::<#parent, #child, _>(route),
                "external lending ancestor keys",
            );
            let route = step.below;
        }
    });

    quote! {
        impl<#decl_trail> __nitori_lending::NodeAt<__nitori_lending::Fact<#anchor>> for #q #where_clause {
            type Route = #route;

            #[inline]
            fn node_at(
                root: __nitori_call::RootMut<'_, Self>,
                _address: __nitori_structure::Address<#root>,
            ) -> __nitori_structure::NodeMut<'_, #anchor, __nitori_call::PartsOf<Self>> {
                let node = root.into_parts();
                #(#mutable)*
                node
            }

            #[inline]
            fn stores_at<'s>(
                root: &'s __nitori_call::RootMut<'_, Self>,
                _address: __nitori_structure::Address<#root>,
            ) -> &'s <<#anchor as __nitori_structure::NodeKind>::Children as
                __nitori_structure::ChildStores<__nitori_call::PartsOf<Self>>>::Stores
            {
                let node = root;
                #(#shared)*
                __nitori_structure::NodeRead::shared_stores(node)
            }

            #[inline]
            fn route_at(route: &__nitori_structure::KeyRoute<#root>) -> &__nitori_structure::KeyRoute<#anchor> {
                #(#key_route)*
                route
            }
        }
    }
}

fn child_path(model: &Model<'_>, anchor: usize, child: usize) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let root = &model.composition.root;
    let anchor_kind = kind(model, anchor);
    let child_kind = kind(model, child);
    let storage = edge_storage(model, anchor, child);

    let trail: Vec<_> = model.chain(anchor).collect();
    let key_for = |index| format_ident!("key_{index}");
    let keys = trail.windows(2).rev().map(|edge| {
        let child = kind(model, edge[0]);
        let parent = kind(model, edge[1]);
        let key = key_for(edge[0]);
        quote! {
            let step = __nitori_driver::expect_live_plan::<#anchor_kind, #q, _>(
                __nitori_driver::child_key_step::<#parent, #child, _>(_route),
                "external lending child path",
            );
            let (#key, _route) = (step.key, step.below);
        }
    });

    let child = quote!(__nitori_structure::KeyAddress::<#anchor_kind, #anchor_kind>::child::<#child_kind, _>(key));
    let address = trail.windows(2).fold(child, |inner, edge| {
        let child = kind(model, edge[0]);
        let parent = kind(model, edge[1]);
        let key = key_for(edge[0]);
        quote! {
            __nitori_structure::KeyAddress::<#parent, #parent>::below::<#child, _, #child_kind>(
                ::core::clone::Clone::clone(#key), #inner
            )
        }
    });

    quote! {
        impl<#decl_trail> __nitori_lending::ChildPath<__nitori_lending::Fact<(#anchor_kind, #child_kind)>> for #q #where_clause {
            type Storage = #storage;

            fn store<'s>(
                root: &'s __nitori_call::RootMut<'_, Self>,
                address: __nitori_structure::Address<#root>,
            ) -> __nitori_structure::ChildRef<'s, Self::Storage, #child_kind, __nitori_call::PartsOf<Self>> {
                let stores = <Self as __nitori_lending::NodeAt<__nitori_lending::Fact<#anchor_kind>>>::stores_at(root, address);
                __nitori_lending::member_store_ref::<#anchor_kind, #child_kind, _, _>(stores)
            }

            fn address(
                _route: &__nitori_structure::KeyRoute<#root>,
                key: <Self::Storage as __nitori_structure::ChildStorage>::Key,
            ) -> __nitori_structure::KeyAddress<#root, #child_kind> {
                #(#keys)*
                #address
            }
        }
    }
}

fn route(model: &Model<'_>, anchor: usize, member: usize) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let anchor_kind = kind(model, anchor);
    let member_kind = kind(model, member);
    let path = member_route(model, anchor, member);
    let body = if anchor == member {
        quote! {
            <Self::Route as __nitori_need::MemberRoute>::from_single(Some(project(__nitori_driver::waker_source(&node), node.data)))
        }
    } else {
        let edges: Vec<_> = model
            .chain(member)
            .take_while(|&i| i != anchor)
            .map(|child| {
                (
                    model.nodes[child]
                        .parent
                        .expect("each route edge has a parent"),
                    child,
                )
            })
            .collect();
        let keys = edges.iter().fold(
            quote!(#DriverCrate::nitori_hetero::list::List0),
            |tail, &(parent, child)| {
                let storage = edge_storage(model, parent, child);
                let below = member_route(model, child, member);
                let key = format_ident!("key_{child}");
                quote!(__nitori_need::Below::<#storage, #below>::prepend_key(#key, #tail))
            },
        );
        let values = edges.iter().fold(
            quote!(::core::iter::once((#keys, project(__nitori_driver::waker_source(&node), node.data), _own.is_own()))),
            |inner, &(parent, child)| {
                let key = format_ident!("key_{child}");
                let parent_kind = kind(model, parent);
                let child_kind = kind(model, child);
                quote! {
                    __nitori_lending::member_store::<#parent_kind, #child_kind, _, _>(node)
                        .iter_mut()
                        .flat_map(move |(#key, node)| {
                            let _own = _own.child::<#child_kind, _>(#key);
                            #inner
                        })
                }
            },
        );
        quote!(<Self::Route as __nitori_need::MemberRoute>::collect(#values))
    };
    quote! {
        impl<#decl_trail> __nitori_lending::MemberPath<__nitori_lending::Fact<(#anchor_kind, #member_kind)>> for #q #where_clause {
            type Route = #path;

            #[inline]
            fn members<'a, V>(
                node: __nitori_structure::NodeMut<'a, #anchor_kind, __nitori_call::PartsOf<Self>>,
                _own: __nitori_lending::BranchMatch<'_, #anchor_kind>,
                project: impl Fn(__nitori_driver::WakerSource, &'a mut <#member_kind as
                    __nitori_structure::KindFor<__nitori_call::PartsOf<Self>>>::Data) -> V + Copy,
            ) -> <<Self::Route as __nitori_need::MemberRoute>::Shape as __nitori_need::Shape>::Out<'a, V>
            where
                V: 'a,
            {
                #body
            }
        }
    }
}
