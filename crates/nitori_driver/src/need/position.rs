//! Pair each declared need with the corresponding element of an opaque position.
use super::{Need, Pos};
use nitori_hetero::{
    list::{FullList, List, for_list_shapes},
    position::{In, Next},
};

/// The position of `Target` in `Needs` when the whole loan has position `P`.
/// Infer `I` with `_` at a call site. The target must occur exactly once
/// for inference to succeed. No component numbers or runtime lookups are used.
///
/// ```
/// use nitori_driver::{need::{NeedPos, OwnAddress, Pos, Ref, View},
///                     nitori_hetero::{List, list_pat}};
/// type Inputs = List![Ref<u8>, OwnAddress, Ref<u16>];
/// fn visit<P: Pos>(_: View<'_, OwnAddress, P>) {}
/// fn forward<P: Pos>(view: View<'_, Inputs, P>) {
///     let list_pat![_, address, _] = view;
///     visit::<NeedPos<P, Inputs, OwnAddress, _>>(address);
/// }
/// ```
///
/// A missing target has no matching position.
///
/// ```compile_fail,E0277
/// use nitori_driver::{need::{ProjectPos, Ref}, nitori_hetero::List};
/// fn select<I>() where List![Ref<u8>]: ProjectPos<Ref<u16>, I> {}
/// select::<_>();
/// ```
///
/// Two occurrences give two possible indices.
///
/// ```compile_fail,E0283
/// use nitori_driver::{need::{ProjectPos, Ref}, nitori_hetero::List};
/// fn select<I>() where List![Ref<u8>, Ref<u8>]: ProjectPos<Ref<u8>, I> {}
/// select::<_>();
/// ```
pub type NeedPos<P, Needs, Target, I> = <Needs as ProjectPos<Target, I>>::At<P>;

/// Type-directed lookup for [`NeedPos`]. A generic helper can name `I` in
/// its bounds and let the caller infer it. Explicit positions follow
/// [`nitori_hetero::position`] and can distinguish repeated occurrences.
#[diagnostic::on_unimplemented(
    message = "cannot find need `{Target}` at this position in `{Self}`"
)]
pub trait ProjectPos<Target: Need, I>: List {
    /// The position paired with this occurrence.
    type At<P: Pos>: Pos;
}

// Mirror the segmented indices used by Lookup. P can be opaque or EmptyPos,
// so advance it one logical element at a time even across a segment boundary.
macro_rules! project {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        $(($item:ident $value:ident))+
    ) => {
        project!(@step [$($item,)+ $r: FullList] [$krate::list::$shape<$($item,)+ $r>]
            [$r] [P] [0 1 2 3 4 5 6] [$($item)+]);
    };
    (@step [$($params:tt)*] [$list:ty] [$r:ident] [$p:ty] [$i:tt $($index:tt)*] [$head:ident $($rest:ident)*]) => {
        impl<$($params)*> ProjectPos<$head, In<$i>> for $list where $head: Need {
            type At<P: Pos> = <$p as Pos>::Head;
        }
        project!(@step [$($params)*] [$list] [$r] [<$p as Pos>::Tail] [$($index)*] [$($rest)*]);
    };
    (@step [$($params:tt)*] [$list:ty] [$r:ident] [$p:ty] [$($index:tt)*] []) => {
        impl<$($params)*, Target: Need, I> ProjectPos<Target, Next<I>> for $list
        where $r: ProjectPos<Target, I> {
            type At<P: Pos> = <$r as ProjectPos<Target, I>>::At<$p>;
        }
    };
}

for_list_shapes!(project);

/// Packs the positions of selected needs in the order of a new view.
/// Use in a call's type arguments so each unique index can be inferred.
/// Destructure the original view and pass only the selected values.
///
/// ```
/// use nitori_driver::{need::{OwnAddress, Pos, Ref, View, subset_pos},
///                     nitori_hetero::{List, list, list_pat}};
/// type Inputs = List![Ref<u8>, Ref<u16>, OwnAddress];
/// fn inner<P: Pos>(_: View<'_, List![OwnAddress, Ref<u8>], P>) {}
/// fn outer<P: Pos>(view: View<'_, Inputs, P>) {
///     let list_pat![byte, _, address] = view;
///     inner::<subset_pos!(P, Inputs; OwnAddress, Ref<u8>)>(list![address, byte]);
/// }
/// ```
#[macro_export]
macro_rules! subset_pos {
    ($p:ty, $needs:ty; $($target:ty),* $(,)?) => {
        $crate::nitori_hetero::List![$($crate::need::NeedPos<$p, $needs, $target, _>),*]
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::need::{AddressPosition, EmptyPos, OwnAddress, Ref};
    use nitori_hetero::List;
    type Inputs = List![
        Ref<u8>,
        Ref<u16>,
        Ref<u32>,
        Ref<u64>,
        Ref<i8>,
        Ref<i16>,
        Ref<i32>,
        Ref<i64>,
        OwnAddress
    ];
    type Positions = List![
        AddressPosition<u8>,
        EmptyPos,
        EmptyPos,
        EmptyPos,
        EmptyPos,
        EmptyPos,
        EmptyPos,
        AddressPosition<u32>,
        AddressPosition<u64>
    ];

    #[test]
    fn selects_across_segments_in_subset_order() {
        fn last<P: Pos<Address = u64>>() {}
        fn subset<P: Pos<Head: Pos<Address = u32>, Tail: Pos<Head: Pos<Address = u8>>>>() {}
        last::<NeedPos<Positions, Inputs, OwnAddress, _>>();
        subset::<crate::subset_pos!(Positions, Inputs; Ref<i64>, Ref<u8>)>();
    }
}
