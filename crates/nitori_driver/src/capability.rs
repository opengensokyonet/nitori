//! Capabilities: what a call takes besides components, put together from
//! needs.
//!
//! A composed capability ([`Capability`], taken with
//! [`Cap`](crate::need::Cap)) is a list of needs and a way to put their
//! view together into an object. It declares no node to start from: its
//! needs are taken around the lend point of the need that takes it, proved
//! with the other needs as if they had been written there, so an overlap
//! between the two does not compile. Taken elsewhere, it is in an
//! [`At`](crate::need::At). Every [`ReactionPoint`](crate::react::ReactionPoint)
//! is a capability too, whose object fires the reactions.
//!
//! A contributed capability (taken with [`Contributed<F, Q>`](Contributed))
//! lends the needs of every part's contribution to the family `F`, in the
//! order of the parts of the composition `Q`. Each contribution implements
//! [`Contribute<F>`](Contribute) to declare its needs. The type is written
//! in the part's own list, [`Part::Contributions`](crate::component::Part::Contributions),
//! as a [`Contribution<F, C>`](Contribution); or in the composition's,
//! [`Composition::Contributions`](crate::call::Composition::Contributions),
//! as a [`PartContribution<O, F, C>`](PartContribution) of the part `O`,
//! for a part that does not know the family. The crate of a family may
//! export a list of these for the parts it knows, which the composition
//! puts in its own list as one item, spliced in. The part and the family
//! are found by their numbers: a family is `#[derive(Numbered)]`, as every
//! part of a composition is. A part that writes nothing
//! for the family, in either place, contributes `()`, with no needs. A
//! contribution written in both places, or twice in one list (the lists
//! spliced in counted), does not compile where the composition is written,
//! whether or not a need takes the family, and neither does a
//! composition's list that names a part the composition does not have.
//!
//! Each part's needs form a branch of a [`Plus`](crate::need::Plus). Parts
//! can take the same component exclusively. Against needs beside the
//! contributed capability, the family counts every component any part takes,
//! exclusive if any part takes it exclusively.
//!
//! A [`ContributedView`] dispatches a sum to the part at the item's
//! alternative ([`DispatchSum`]), runs every part in order ([`EachPart`]),
//! or lends one part by name ([`ContributedView::part`]). Dispatch and
//! iteration lend the selected part's needs to its [`DispatchRun`] or
//! [`EachRun`] method and return the loan before lending another part.
//! Each method is generic over the position of those needs, so it can
//! take short loans from a `Plus` of its own. A part with no contribution
//! dispatches an empty alternative and does nothing during iteration.
//!
//! A family, a part that lists its contribution, a part whose contribution
//! the composition's list gives, spliced in from what the family's crate
//! exports, and a part with none:
//!
//! ```
//! #![feature(impl_trait_in_assoc_type)]
//! use nitori_driver::{
//!     __private::calls::{Count, Item, Root, StillClock, Total},
//!     capability::{Contribute, ContributedView, Contribution, EachRun, PartContribution},
//!     component::Part,
//!     composition,
//!     frunk_core::{HList, hlist_pat},
//!     id::Numbered,
//!     need::{Pos, Ref, View},
//!     structure::Share,
//! };
//!
//! /// The family: what every part says of the total, counted.
//! #[derive(Numbered)]
//! struct Tally;
//! /// A contribution to the family: the root's total, read.
//! struct TotalTally;
//! impl Contribute<Tally> for TotalTally {
//!     type Needs = HList![Ref<Total>];
//! }
//! impl EachRun<Tally, u32> for TotalTally {
//!     fn each_run<P: Pos>(hlist_pat![total]: View<'_, Self::Needs, P>, n: &mut u32) {
//!         *n += total.0 + 1;
//!     }
//! }
//!
//! /// A part that knows the family, and lists its contribution.
//! #[derive(Numbered)]
//! struct Counter;
//! impl<L> Part<L> for Counter {
//!     type Args = ();
//!     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//!     type Contributions = HList![Contribution<Tally, TotalTally>];
//! }
//! /// Two parts that do not know it.
//! #[derive(Numbered)]
//! struct Audit;
//! impl<L> Part<L> for Audit {
//!     type Args = ();
//! }
//! #[derive(Numbered)]
//! struct Quiet;
//! impl<L> Part<L> for Quiet {
//!     type Args = ();
//! }
//! /// What the family's crate exports for the parts it knows.
//! type TallyOfAudit = HList![PartContribution<Audit, Tally, TotalTally>];
//!
//! struct Q;
//! composition!(impl for Q: Root, HList![Counter, Audit, Quiet], StillClock, u8, HList![TallyOfAudit]);
//!
//! fn count<P: Pos>(mut parts: ContributedView<'_, Tally, Q, P>) -> u32 {
//!     let mut n = 0;
//!     parts.each_part(&mut n);
//!     n
//! }
//! ```
//!
//! The counter's contribution written in the composition's list as well,
//! though no need takes the family:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Count, Item, Root, StillClock, Total},
//! #     capability::{Contribute, Contribution, PartContribution},
//! #     component::Part,
//! #     composition,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Ref,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct TotalTally;
//! # impl Contribute<Tally> for TotalTally {
//! #     type Needs = HList![Ref<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//! #     type Contributions = HList![Contribution<Tally, TotalTally>];
//! # }
//! struct Q;
//! composition!(
//!     impl for Q: Root, HList![Counter], StillClock, u8,
//!     HList![PartContribution<Counter, Tally, TotalTally>],
//! );
//! ```
//!
//! Written twice in the composition's list:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Count, Item, Root, StillClock, Total},
//! #     capability::{Contribute, Contribution, PartContribution},
//! #     component::Part,
//! #     composition,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Ref,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct TotalTally;
//! # impl Contribute<Tally> for TotalTally {
//! #     type Needs = HList![Ref<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//! # }
//! struct Q;
//! composition!(
//!     impl for Q: Root, HList![Counter], StillClock, u8,
//!     HList![
//!         PartContribution<Counter, Tally, TotalTally>,
//!         PartContribution<Counter, Tally, TotalTally>,
//!     ],
//! );
//! ```
//!
//! Written twice in the part's own list:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Count, Item, Root, StillClock, Total},
//! #     capability::{Contribute, Contribution, PartContribution},
//! #     component::Part,
//! #     composition,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Ref,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct TotalTally;
//! # impl Contribute<Tally> for TotalTally {
//! #     type Needs = HList![Ref<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//! #     type Contributions = HList![Contribution<Tally, TotalTally>, Contribution<Tally, TotalTally>];
//! # }
//! struct Q;
//! composition!(impl for Q: Root, HList![Counter], StillClock, u8);
//! ```
//!
//! Written in a list spliced in and again beside it:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Count, Item, Root, StillClock, Total},
//! #     capability::{Contribute, Contribution, PartContribution},
//! #     component::Part,
//! #     composition,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Ref,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct TotalTally;
//! # impl Contribute<Tally> for TotalTally {
//! #     type Needs = HList![Ref<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//! # }
//! type TallyOfCounter = HList![PartContribution<Counter, Tally, TotalTally>];
//! struct Q;
//! composition!(
//!     impl for Q: Root, HList![Counter], StillClock, u8,
//!     HList![TallyOfCounter, PartContribution<Counter, Tally, TotalTally>],
//! );
//! ```
//!
//! A composition's list that names a part the composition does not have:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Count, Item, Root, StillClock, Total},
//! #     capability::{Contribute, PartContribution},
//! #     component::Part,
//! #     composition,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Ref,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct TotalTally;
//! # impl Contribute<Tally> for TotalTally {
//! #     type Needs = HList![Ref<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>, Share<Item, HList![Count]>];
//! # }
//! #[derive(Numbered)]
//! struct Audit;
//! struct Q;
//! composition!(
//!     impl for Q: Root, HList![Counter], StillClock, u8,
//!     HList![PartContribution<Audit, Tally, TotalTally>],
//! );
//! ```
//!
//! The examples that follow use the structure of [`need`](crate::need). Taking a
//! link's planning, with the connection's core beside it:
//!
//! ```
//! # use nitori_driver::{__private::doc::*, frunk_core::{HList, hlist_pat}, need::*};
//! use nitori_driver::capability::Capability;
//!
//! /// Planning a packet: the planner, exclusive, and the link's core.
//! struct Planning;
//! struct Plan<'t> {
//!     planner: &'t mut Planner,
//!     core: &'t LinkCore,
//! }
//! impl Capability for Planning {
//!     type Needs = HList![Mut<Planner>, Ref<LinkCore>];
//!     type Object<'t, P: Pos> = Plan<'t>;
//!     fn assemble<'t, P: Pos>(view: View<'t, Self::Needs, P>) -> Plan<'t> {
//!         let hlist_pat![planner, core] = view;
//!         Plan { planner, core }
//!     }
//! }
//! lends!(LinkPath, HList![Cap<Planning>, Ref<ConnCore>]);
//! // Every link's planning, from the connection.
//! lends!(Conn, HList![Under<ConnCore, At<Planner, Cap<Planning>>>]);
//! ```
//!
//! A contributed capability lent, the parts' labels read in turn; the one
//! part of the structure contributes its label, which the composition
//! `Q` lists:
//!
//! ```
//! # use nitori_driver::{__private::doc::*, frunk_core::{HList, hlist_pat}, id::Numbered, need::*};
//! use nitori_driver::capability::{Contribute, Contributed, ContributedView, EachRun, PartContribution};
//!
//! /// The family: every part's label, counted.
//! #[derive(Numbered)]
//! struct Labels;
//! /// What `V1` contributes: its label.
//! struct V1Labels;
//! impl Contribute<Labels> for V1Labels {
//!     type Needs = HList![Ref<Label>];
//! }
//! impl EachRun<Labels, u32> for V1Labels {
//!     fn each_run<P: Pos>(hlist_pat![_label]: View<'_, Self::Needs, P>, count: &mut u32) {
//!         *count += 1;
//!     }
//! }
//! # type Q = Composed<HList![PartContribution<V1, Labels, V1Labels>]>;
//! lends!(Conn, HList![Contributed<Labels, Q>, Ref<ConnCore>]);
//!
//! fn count<P: Pos>(mut parts: ContributedView<'_, Labels, Q, P>) -> u32 {
//!     let mut n = 0;
//!     parts.each_part(&mut n);
//!     n
//! }
//! ```
//!
//! A part's contribution and another need taking the same component, one of them
//! exclusive, overlap:
//!
//! ```compile_fail,E0277
//! # use nitori_driver::{__private::doc::*, frunk_core::{HList, hlist_pat}, id::Numbered, need::*};
//! # use nitori_driver::capability::{Contribute, Contributed, PartContribution};
//! # #[derive(Numbered)]
//! # struct Labels;
//! # struct V1Labels;
//! # impl Contribute<Labels> for V1Labels {
//! #     type Needs = HList![Ref<Label>];
//! # }
//! # type Q = Composed<HList![PartContribution<V1, Labels, V1Labels>]>;
//! lends!(Conn, HList![Contributed<Labels, Q>, Mut<Label>]);
//! ```
use frunk_core::hlist::HNil;

use crate::need::{Need, Pos, View};

mod contributed;
pub(crate) mod contribution;
pub use contributed::{
    Contributed, ContributedView, DispatchRun, DispatchSum, EachPart, EachRun, PartNeeds,
};
pub use contribution::{Contribution, ContributionNeeds, PartContribution};

// ---------------------------------------------------------------- composed capabilities

/// A composed capability: needs, and the object made of their view.
///
/// The needs are taken around the lend point of the
/// [`Cap`](crate::need::Cap) that takes it; they may take other
/// capabilities, and `+`. The object depends on the position `P` of the
/// needs only as their view does, so code generic over the structure uses
/// it through what it declares.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a capability",
    note = "a capability is a composed one, implementing `Capability`, or a part's reaction point, implementing `ReactionPoint`; the driver's own points `NodeStarted` and `NodeEnding` are fired by the driver only"
)]
pub trait Capability: 'static {
    /// The needs.
    type Needs: Need;
    /// The object, lent for `'t`, of the needs' view at `P`.
    type Object<'t, P: Pos>;
    /// Put the object together.
    fn assemble<'t, P: Pos>(view: View<'t, Self::Needs, P>) -> Self::Object<'t, P>;
}

// ---------------------------------------------------------------- contributed capabilities

/// What the type `Self` needs to contribute to the family `F`.
///
/// The part lists it as a [`Contribution`], or the composition lists it
/// as a [`PartContribution`]. An unlisted part contributes `()`. The
/// type can define how to use the short loan with [`DispatchRun`] or
/// [`EachRun`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is listed as a contribution to the family `{F}` and does not implement `Contribute<{F}>`",
    note = "a contribution implements `Contribute<{F}>` to declare the needs of its part's branch"
)]
pub trait Contribute<F> {
    /// The needs of this contribution.
    type Needs: Need;
}

/// The contribution of a part that has none: no needs.
impl<F> Contribute<F> for () {
    type Needs = HNil;
}
