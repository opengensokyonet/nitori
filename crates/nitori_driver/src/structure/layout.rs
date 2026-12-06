//! The data a composition stores for each node kind.

use core::marker::PhantomData;

/// A list of declared parts and the associated layout selected by the composition.
#[doc(hidden)]
pub struct PartsWithRows<Parts, Rows>(Parts, PhantomData<fn() -> Rows>);

/// The concrete row type selected by a composition's declarations.
///
/// Each composition checks the raw row once where it declares this type.
#[doc(hidden)]
pub trait StoredRow<K, Parts> {
    /// The component storage.
    type Stored: 'static;
}

/// Checks that the declared field types match the part and constructor order.
#[doc(hidden)]
pub fn check_stored_row<K, Parts, Layout>()
where
    Parts: super::share::SharesIn<K, PartsWithRows<Parts, Layout>>,
    Layout: StoredRow<K, Parts>
        + RowLayout<
            K,
            <Parts as super::share::SharesIn<K, PartsWithRows<Parts, Layout>>>::Data,
            Stored = <Layout as StoredRow<K, Parts>>::Stored,
        >,
{
}

/// The generated storage of a node's shares, initialized from the constructors
/// in part and constructor output order.
#[doc(hidden)]
pub trait RowLayout<K, Raw> {
    /// The component storage.
    type Stored: 'static;
    /// Places the constructed component values in their fields.
    fn store(data: Raw) -> Self::Stored;
}

#[macro_export]
#[doc(hidden)]
macro_rules! __compose_component_row {
    (
        [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
        $parts:ty; $layout:ty; $vis:vis $storage:ident; $kind:ty;
        $([$($field:ident: $ty:ty),* $(,)?]),* $(,)?
    ) => {
        /// The components of this kind stored in their named fields.
        #[allow(non_camel_case_types)]
        $vis struct $storage<
            $($($field,)*)*
            Unit = (),
        > {
            $($($field: $field,)*)*
            // Keeps the declaration usable for a kind with no components.
            end: Unit,
        }

        #[allow(non_camel_case_types)]
        impl<$($($field,)*)*> $storage<$($($field,)*)*> {
            /// Places the constructed values in the component fields.
            #[allow(clippy::too_many_arguments)]
            pub fn from_fields($($($field: $field,)*)*) -> Self {
                Self { $($($field,)*)* end: () }
            }
        }

        impl<$($g_decl_trail)*> $crate::structure::StoredRow<$kind, $parts> for $layout
        where $($g_where)*
        {
            type Stored = $storage<$($($ty,)*)*>;
        }

        const _: () = {
            #[allow(dead_code)]
            fn __nitori_check_stored_row<$($g_decl_trail)*>() where $($g_where)* {
                $crate::structure::check_stored_row::<$kind, $parts, $layout>();
            }
        };

        #[allow(non_camel_case_types)]
        impl<$($g_decl_trail)* $($($field: 'static,)*)*> $crate::structure::RowLayout<
            $kind, $crate::nitori_hetero::List![$($crate::nitori_hetero::List![$($field),*]),*]
        > for $layout
        where $($g_where)*
        {
            type Stored = $storage<$($($field,)*)*>;

            fn store(
                raw: $crate::nitori_hetero::List![$($crate::nitori_hetero::List![$($field),*]),*]
            ) -> Self::Stored {
                let $crate::nitori_hetero::list_pat![
                    $($crate::nitori_hetero::list_pat![$($field),*]),*
                ] = raw;
                $storage::from_fields($($($field,)*)*)
            }
        }
    };
}
