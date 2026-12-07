//! Precompiled helper traits for projecting component and list arguments.

use nitori_hetero::list::{FullList, List1, List2, List3, List4, List5, List6, List7};

use super::{
    At, Branch2, Branch3, Branch4, BranchLeaf, EachChild, FromPart, Mut, Ref, SequentialNeeds,
    Under, WakerOf,
};

macro_rules! unary_arg {
    ($($(#[$meta:meta])* $trait:ident => $ctor:ident),+ $(,)?) => {$(
        $(#[$meta])*
        pub trait $trait {
            /// The projected argument type.
            type Output;
        }

        impl<T> $trait for $ctor<T> {
            type Output = T;
        }
    )+};
}

unary_arg! {
    /// Extracts the component type from [`Mut`].
    MutArg => Mut,
    /// Extracts the component type from [`Ref`].
    RefArg => Ref,
    /// Extracts the component type from [`WakerOf`].
    WakerOfArg => WakerOf,
    /// Extracts the inner branch type from [`BranchLeaf`].
    BranchLeafNeed => BranchLeaf,
    /// Extracts the branch list type from [`SequentialNeeds`].
    SequentialBranches => SequentialNeeds,
}

/// Extracts the inner need from [`FromPart`].
pub trait FromPartInner {
    /// The projected inner need type.
    type Output;
}

impl<P, N> FromPartInner for FromPart<P, N> {
    type Output = N;
}

/// Extracts the anchor component from [`Under`].
pub trait UnderAnchor {
    /// The projected anchor component type.
    type Output;
}

impl<A, T> UnderAnchor for Under<A, T> {
    type Output = A;
}

/// Extracts the member need from [`Under`].
pub trait UnderInner {
    /// The projected member need type.
    type Output;
}

impl<A, T> UnderInner for Under<A, T> {
    type Output = T;
}

/// Extracts the relocated need from [`At`].
pub trait AtInner {
    /// The projected inner need type.
    type Output;
}

impl<B, T> AtInner for At<B, T> {
    type Output = T;
}

/// Extracts the anchor component from [`EachChild`].
pub trait EachChildAnchor {
    /// The projected anchor component type.
    type Output;
}

impl<A, C, T> EachChildAnchor for EachChild<A, C, T> {
    type Output = A;
}

/// Extracts the child need from [`EachChild`].
pub trait EachChildInner {
    /// The projected child need type.
    type Output;
}

impl<A, C, T> EachChildInner for EachChild<A, C, T> {
    type Output = T;
}

/// Extracts the first child subtree from [`Branch2`], [`Branch3`], or [`Branch4`].
pub trait BranchChild0 {
    /// The first child subtree type.
    type Output;
}

impl<B0, B1> BranchChild0 for Branch2<B0, B1> {
    type Output = B0;
}

impl<B0, B1, B2> BranchChild0 for Branch3<B0, B1, B2> {
    type Output = B0;
}

impl<B0, B1, B2, B3> BranchChild0 for Branch4<B0, B1, B2, B3> {
    type Output = B0;
}

/// Extracts the second child subtree from [`Branch2`], [`Branch3`], or [`Branch4`].
pub trait BranchChild1 {
    /// The second child subtree type.
    type Output;
}

impl<B0, B1> BranchChild1 for Branch2<B0, B1> {
    type Output = B1;
}

impl<B0, B1, B2> BranchChild1 for Branch3<B0, B1, B2> {
    type Output = B1;
}

impl<B0, B1, B2, B3> BranchChild1 for Branch4<B0, B1, B2, B3> {
    type Output = B1;
}

/// Extracts the third child subtree from [`Branch3`] or [`Branch4`].
pub trait BranchChild2 {
    /// The third child subtree type.
    type Output;
}

impl<B0, B1, B2> BranchChild2 for Branch3<B0, B1, B2> {
    type Output = B2;
}

impl<B0, B1, B2, B3> BranchChild2 for Branch4<B0, B1, B2, B3> {
    type Output = B2;
}

/// Extracts the fourth child subtree from [`Branch4`].
pub trait BranchChild3 {
    /// The fourth child subtree type.
    type Output;
}

impl<B0, B1, B2, B3> BranchChild3 for Branch4<B0, B1, B2, B3> {
    type Output = B3;
}

/// Extracts the trailing segment tail from a canonical list segment.
pub trait ListSegTail {
    /// The remaining full-segment tail type.
    type Output;
}

macro_rules! list_seg_tail {
    ($($shape:ident [$($item:ident),+]);+ $(;)?) => {$(
        impl<$($item,)+ R: FullList> ListSegTail for $shape<$($item,)+ R> {
            type Output = R;
        }
    )+};
}

list_seg_tail! {
    List1[T0];
    List2[T0, T1];
    List3[T0, T1, T2];
    List4[T0, T1, T2, T3];
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

macro_rules! list_item_trait {
    ($trait:ident, $out:ident, $doc:literal; $($shape:ident [$($item:ident),+]);+ $(;)?) => {
        #[doc = $doc]
        pub trait $trait {
            /// The projected element type.
            type Output;
        }

        $(
            impl<$($item,)+ R: FullList> $trait for $shape<$($item,)+ R> {
                type Output = $out;
            }
        )+
    };
}

list_item_trait! {
    ListItem0, T0, "Extracts item 0 from a canonical list segment.";
    List1[T0];
    List2[T0, T1];
    List3[T0, T1, T2];
    List4[T0, T1, T2, T3];
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem1, T1, "Extracts item 1 from a canonical list segment.";
    List2[T0, T1];
    List3[T0, T1, T2];
    List4[T0, T1, T2, T3];
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem2, T2, "Extracts item 2 from a canonical list segment.";
    List3[T0, T1, T2];
    List4[T0, T1, T2, T3];
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem3, T3, "Extracts item 3 from a canonical list segment.";
    List4[T0, T1, T2, T3];
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem4, T4, "Extracts item 4 from a canonical list segment.";
    List5[T0, T1, T2, T3, T4];
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem5, T5, "Extracts item 5 from a canonical list segment.";
    List6[T0, T1, T2, T3, T4, T5];
    List7[T0, T1, T2, T3, T4, T5, T6];
}

list_item_trait! {
    ListItem6, T6, "Extracts item 6 from a canonical list segment.";
    List7[T0, T1, T2, T3, T4, T5, T6];
}
