//! Re-exports declaration callbacks alongside `use` and `type` items.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{
    Attribute, Error, Ident, Item, Path, Result, Token, Type, UseTree, Visibility,
    parse::{Parse, ParseStream},
};

use super::declarations::type_path;

const VALID_ROLES: &[&str] = &[
    "Build",
    "Component",
    "CallKind",
    "Reaction",
    "HandleRequest",
    "Capability",
    "Contribute",
    "part",
];

struct ReexportArgs {
    roles: Vec<Ident>,
    from: Option<Path>,
}

impl Parse for ReexportArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut roles: Vec<Ident> = Vec::new();
        let mut from: Option<Path> = None;

        while !input.is_empty() {
            if input.peek(Ident) && input.peek2(Token![=]) {
                let key: Ident = input.parse()?;
                input.parse::<Token![=]>()?;
                if key == "from" {
                    if from.is_some() {
                        return Err(Error::new_spanned(
                            key,
                            "duplicate `from` option in `reexport_declarations`",
                        ));
                    }
                    from = Some(Path::parse_mod_style(input)?);
                } else {
                    return Err(Error::new_spanned(
                        key,
                        "unknown option in `reexport_declarations`; expected `from = <module_path>`",
                    ));
                }
            } else {
                let role: Ident = input.parse()?;
                if !VALID_ROLES.iter().any(|&valid| role == valid) {
                    let message = if role == "from" {
                        "unknown declaration role `from`; use `from = <module_path>` to override the source module".to_owned()
                    } else {
                        format!(
                            "unknown declaration role `{role}`; expected one of: {}",
                            VALID_ROLES.join(", ")
                        )
                    };
                    return Err(Error::new_spanned(role, message));
                }
                if roles.contains(&role) {
                    return Err(Error::new_spanned(
                        &role,
                        format!("duplicate declaration role `{role}`"),
                    ));
                }
                roles.push(role);
            }

            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        if roles.is_empty() {
            return Err(Error::new(
                Span::call_site(),
                "expected at least one declaration role in `reexport_declarations`",
            ));
        }

        Ok(Self { roles, from })
    }
}

struct ReexportTarget {
    leading_colon: bool,
    prefix: Vec<Ident>,
    src: Ident,
    dst: Ident,
}

fn collect_use_targets(
    tree: &UseTree,
    leading_colon: bool,
    prefix: &mut Vec<Ident>,
    out: &mut Vec<ReexportTarget>,
) -> Result<()> {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.clone());
            collect_use_targets(&path.tree, leading_colon, prefix, out)?;
            prefix.pop();
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_use_targets(item, leading_colon, prefix, out)?;
            }
        }
        UseTree::Name(name) => {
            if name.ident == "self" {
                return Err(Error::new_spanned(
                    name,
                    "cannot re-export declarations for `self`; name each item explicitly",
                ));
            }
            out.push(ReexportTarget {
                leading_colon,
                prefix: prefix.clone(),
                src: name.ident.clone(),
                dst: name.ident.clone(),
            });
        }
        UseTree::Rename(rename) => {
            if rename.ident == "self" {
                return Err(Error::new_spanned(
                    rename,
                    "cannot re-export declarations for `self`; name each item explicitly",
                ));
            }
            if rename.rename == "_" {
                return Err(Error::new_spanned(
                    rename,
                    "cannot re-export declarations with `as _`",
                ));
            }
            out.push(ReexportTarget {
                leading_colon,
                prefix: prefix.clone(),
                src: rename.ident.clone(),
                dst: rename.rename.clone(),
            });
        }
        UseTree::Glob(glob) => {
            return Err(Error::new_spanned(
                glob,
                "cannot re-export declarations from a glob `use *`; name each item explicitly",
            ));
        }
    }
    Ok(())
}

fn collect_type_target(ty: &Type, alias: &Ident, has_from: bool) -> Result<ReexportTarget> {
    let path = type_path(ty)?;
    let Some(last) = path.segments.last() else {
        return Err(Error::new_spanned(ty, "expected a named type"));
    };
    let rest_len = path.segments.len() - 1;
    let mut prefix = Vec::with_capacity(rest_len);
    for segment in path.segments.iter().take(rest_len) {
        if !has_from && !segment.arguments.is_empty() {
            return Err(Error::new_spanned(
                segment,
                "a declaration callback path cannot have generic qualifiers",
            ));
        }
        prefix.push(segment.ident.clone());
    }
    Ok(ReexportTarget {
        leading_colon: path.leading_colon.is_some(),
        prefix,
        src: last.ident.clone(),
        dst: alias.clone(),
    })
}

fn emit_reexports(
    vis: &Visibility,
    cfgs: &[&Attribute],
    targets: &[ReexportTarget],
    args: &ReexportArgs,
) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    for target in targets {
        let same_name = target.src == target.dst;
        if args.from.is_none() && !target.leading_colon && target.prefix.is_empty() && same_name {
            return Err(Error::new_spanned(
                &target.src,
                "cannot re-export declarations without a source module path when the name is unchanged; specify `from = <module_path>` or a qualified path",
            ));
        }

        for role in &args.roles {
            let src_cb = format_ident!("__nitori_{role}_{}", target.src, span = target.src.span());
            let dst_cb = format_ident!("__nitori_{role}_{}", target.dst, span = target.dst.span());
            let source_path = match &args.from {
                Some(from_path) => quote!(#from_path::#src_cb),
                None if target.leading_colon || !target.prefix.is_empty() => {
                    let colon = target.leading_colon.then(|| quote!(::));
                    let prefix = &target.prefix;
                    quote!(#colon #(#prefix::)* #src_cb)
                }
                None => quote!(self::#src_cb),
            };
            let import = if same_name {
                quote!(#vis use #source_path;)
            } else {
                quote!(#vis use #source_path as #dst_cb;)
            };
            out.extend(quote! {
                #(#cfgs)*
                #[doc(hidden)]
                #[allow(unused_imports, reason = "a composition may use only some of the re-exported declarations")]
                #import
            });
        }
    }
    Ok(out)
}

pub(crate) fn reexport_declarations(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let args: ReexportArgs = syn::parse2(attr)?;
    let item: Item = syn::parse2(item)?;

    let (vis, attrs, targets) = match &item {
        Item::Use(item_use) => {
            let mut targets = Vec::new();
            let mut prefix = Vec::new();
            collect_use_targets(
                &item_use.tree,
                item_use.leading_colon.is_some(),
                &mut prefix,
                &mut targets,
            )?;
            if targets.is_empty() {
                return Err(Error::new_spanned(
                    item_use,
                    "expected at least one named item in `use`",
                ));
            }
            (&item_use.vis, &item_use.attrs, targets)
        }
        Item::Type(item_type) => {
            let target = collect_type_target(&item_type.ty, &item_type.ident, args.from.is_some())?;
            (&item_type.vis, &item_type.attrs, vec![target])
        }
        other => {
            return Err(Error::new_spanned(
                other,
                "`#[reexport_declarations]` can only be applied to `use` or `type` items",
            ));
        }
    };

    let cfgs: Vec<&Attribute> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .collect();
    let reexports = emit_reexports(vis, &cfgs, &targets, &args)?;
    let original = item.into_token_stream();
    Ok(quote! {
        #original
        #reexports
    })
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::reexport_declarations;

    #[test]
    fn reexports_grouped_use_with_rename_and_roles() {
        let out = reexport_declarations(
            quote!(Build, Component),
            quote!(
                /// Doc preserved.
                pub use inner::{Foo, Bar as Baz};
            ),
        )
        .expect("valid reexport");
        let rendered = out.to_string();
        assert!(rendered.contains("pub use inner :: { Foo , Bar as Baz } ;"));
        assert!(rendered.contains("pub use inner :: __nitori_Build_Foo ;"));
        assert!(rendered.contains("pub use inner :: __nitori_Component_Foo ;"));
        assert!(rendered.contains("pub use inner :: __nitori_Build_Bar as __nitori_Build_Baz ;"));
        assert!(
            rendered
                .contains("pub use inner :: __nitori_Component_Bar as __nitori_Component_Baz ;")
        );
    }

    #[test]
    fn reexports_leading_colon_and_from_override() {
        let out = reexport_declarations(
            quote!(from = crate::keys::driver, Build),
            quote!(
                pub(crate) use ::external::m::Key as Alias;
            ),
        )
        .expect("valid from override");
        let rendered = out.to_string();
        assert!(rendered.contains("pub (crate) use :: external :: m :: Key as Alias ;"));
        assert!(
            rendered.contains(
                "pub (crate) use crate :: keys :: driver :: __nitori_Build_Key as __nitori_Build_Alias ;"
            )
        );

        let leading = reexport_declarations(
            quote!(part),
            quote!(
                pub use ::external::m::PartImpl;
            ),
        )
        .expect("leading colon preserved");
        assert!(
            leading
                .to_string()
                .contains("pub use :: external :: m :: __nitori_part_PartImpl ;")
        );
    }

    #[test]
    fn reexports_type_alias_with_and_without_prefix() {
        let bare = reexport_declarations(
            quote!(Build, Component),
            quote!(
                pub type ZeroRttReceiving<T> = ReceiveKeys<T>;
            ),
        )
        .expect("bare type alias");
        let bare_s = bare.to_string();
        assert!(bare_s.contains("pub type ZeroRttReceiving < T > = ReceiveKeys < T > ;"));
        assert!(bare_s.contains(
            "pub use self :: __nitori_Build_ReceiveKeys as __nitori_Build_ZeroRttReceiving ;"
        ));
        assert!(bare_s.contains("pub use self :: __nitori_Component_ReceiveKeys as __nitori_Component_ZeroRttReceiving ;"));

        let prefixed = reexport_declarations(
            quote!(Capability),
            quote!(
                pub(super) type LocalCap = other::InnerCap<u8>;
            ),
        )
        .expect("prefixed type alias");
        assert!(
            prefixed
                .to_string()
                .contains("pub (super) use other :: __nitori_Capability_InnerCap as __nitori_Capability_LocalCap ;")
        );
    }

    #[test]
    fn rejects_invalid_arguments_and_targets() {
        let cases = [
            (
                quote!(),
                quote!(
                    pub use inner::Foo;
                ),
                "at least one",
            ),
            (
                quote!(from = inner),
                quote!(
                    pub use inner::Foo;
                ),
                "at least one",
            ),
            (
                quote!(Build, Build),
                quote!(
                    pub use inner::Foo;
                ),
                "duplicate declaration role",
            ),
            (
                quote!(UnknownRole),
                quote!(
                    pub use inner::Foo;
                ),
                "unknown declaration role",
            ),
            (
                quote!(Build, from = a, from = b),
                quote!(
                    pub use inner::Foo;
                ),
                "duplicate `from`",
            ),
            (
                quote!(Build, via = a),
                quote!(
                    pub use inner::Foo;
                ),
                "unknown option",
            ),
            (
                quote!(Build),
                quote!(
                    pub use inner::*;
                ),
                "glob `use *`",
            ),
            (
                quote!(Build),
                quote!(
                    pub use inner::{self, Foo};
                ),
                "`self`",
            ),
            (
                quote!(Build),
                quote!(
                    pub struct Foo;
                ),
                "`use` or `type`",
            ),
            (
                quote!(Build),
                quote!(
                    pub type Tuple = (u8, u16);
                ),
                "named type",
            ),
            (
                quote!(Build),
                quote!(
                    pub use Foo;
                ),
                "without a source module path",
            ),
        ];
        for (attr, item, expected) in cases {
            let err = reexport_declarations(attr, item).unwrap_err();
            assert!(
                err.to_string().contains(expected),
                "expected `{expected}` in `{err}`"
            );
        }
    }

    #[test]
    fn forwards_cfg_attributes_to_generated_reexports() {
        let out = reexport_declarations(
            quote!(Component),
            quote!(
                #[cfg(feature = "x")]
                pub use inner::Foo;
            ),
        )
        .expect("valid cfg reexport");
        let rendered = out.to_string();
        assert!(rendered.contains(r#"# [cfg (feature = "x")] pub use inner :: Foo ;"#));
        assert!(rendered.contains(
            r#"# [cfg (feature = "x")] # [doc (hidden)] # [allow (unused_imports , reason = "a composition may use only some of the re-exported declarations")] pub use inner :: __nitori_Component_Foo ;"#
        ));
    }
}
