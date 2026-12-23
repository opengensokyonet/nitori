use nitori_driver::{
    call::RootOf,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    driver::{Driver, Lend, Lent, OperateError},
    export_needs,
    id::Numbered,
    need::{
        At, Cap, EachChild, Fire, Members, Mut, Pos, Ref, ScopeSource, SequentialNeeds, Shape,
        Under, View,
    },
    nitori_hetero::{List, list_pat},
    part,
    react::{Deferred, Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
pub struct Leaf;

impl NodeKind for Leaf {
    type Children = List![];
    type Start = u32;
}

#[derive(Numbered)]
pub struct Counter(pub u32);

#[derive(Numbered)]
pub struct Changed;

impl ReactionPoint for Changed {
    type Payload<'a> = u32;
}

/// Declares the part `$part` with a reaction to this crate's [`Changed`], named
/// through `$crate` as macros name the types of their own crate.
#[macro_export]
macro_rules! observe_changed {
    ($part:ident, $kind:ident, $reaction:ident $(if $guard:ty)?) => {
        #[derive(::nitori_driver::id::Numbered)]
        struct $part;
        ::nitori_driver::part! {
            impl<L> Part<L> for $part {
                type Args = ();
                components [];
                reactions [$kind: [$crate::Changed => $reaction $(if $guard)?]];
            }
        }
    };
}

#[derive(Numbered)]
pub struct Recount;

impl ReactionPoint for Recount {
    type Payload<'a> = ();
    type Timing = Deferred;
}

/// Invokes `$callback` with this crate's deferred point [`Recount`], named
/// through `$crate`, after `$tokens`.
#[macro_export]
macro_rules! with_recount {
    ($callback:ident! { $($tokens:tt)* }) => {
        $callback! { $($tokens)* [$crate::Recount] }
    };
}

pub struct Apply;

#[export_needs(export)]
impl Reaction<Changed> for Apply {
    type Needs = Mut<Counter>;

    fn run<P: Pos>(counter: View<'_, Self::Needs, P>, amount: u32) {
        counter.0 += amount;
    }
}

pub type Change = SequentialNeeds<List![Mut<Counter>, Fire<Changed>, Ref<Counter>]>;

pub fn bump_and_fire<Q: Lend<K, Change>, K: NodeKind>(
    driver: &mut Driver<Q>,
    at: &KeyAddress<RootOf<Q>, K>,
) -> Result<Option<u32>, OperateError> {
    driver.lend::<K, Change, _>(at, |sequence: Lent<'_, Q, K, Change>| {
        let (_, sequence) = sequence.next(|counter| counter.0 += 2);
        let (_, sequence) = sequence.next(|mut changed| changed.fire(3));
        sequence.next(|counter| counter.0).0
    })
}

#[derive(Numbered)]
pub struct LeafValue(pub u32);

pub struct ReadCounter;

impl Capability for ReadCounter {
    type Needs = List![Ref<Counter>, Ref<Counter>];
    type Object<'a, P: Pos> = (u32, bool);

    fn assemble<P: Pos>(list_pat![left, right]: View<'_, Self::Needs, P>) -> Self::Object<'_, P> {
        (left.0, core::ptr::eq(left, right))
    }
}

pub type Selected = At<LeafValue, List![Ref<LeafValue>, Cap<ReadCounter>]>;

#[derive(Debug, PartialEq, Eq)]
pub struct SelectedValues {
    pub leaf: u32,
    pub counter: u32,
    pub shared_slot: bool,
}

pub fn read_selected<Q: Lend<K, Selected>, K: NodeKind>(
    driver: &mut Driver<Q>,
    at: &KeyAddress<RootOf<Q>, K>,
) -> Result<Option<SelectedValues>, OperateError> {
    driver.lend::<K, Selected, _>(at, |list_pat![leaf, (counter, shared_slot)]| {
        SelectedValues {
            leaf: leaf.0,
            counter,
            shared_slot,
        }
    })
}

pub type Children = EachChild<Counter, LeafValue, List![Mut<Counter>, Mut<LeafValue>]>;

pub fn update_children<Q, K>(
    driver: &mut Driver<Q>,
    at: &KeyAddress<RootOf<Q>, K>,
) -> Result<Option<Vec<(u32, u32)>>, OperateError>
where
    Q: Lend<K, Children, Position: Pos<Scope: ScopeSource<Key = u32>>>,
    K: NodeKind,
{
    driver.lend::<K, Children, _>(at, |mut scope| {
        let mut visited = Vec::new();
        scope.for_each_mut(|&key, list_pat![counter, leaf]| {
            visited.push((key, counter.0));
            counter.0 += leaf.0;
            leaf.0 += counter.0;
        });
        visited
    })
}

pub type LeafValues = Under<Counter, Ref<LeafValue>>;

pub fn read_members<Q, K>(
    driver: &mut Driver<Q>,
    at: &KeyAddress<RootOf<Q>, K>,
) -> Result<Option<Vec<(u32, u32)>>, OperateError>
where
    Q: Lend<K, LeafValues, Position: Pos<Shape: Shape<Key = u32>>>,
    K: NodeKind,
{
    driver.lend::<K, LeafValues, _>(at, |view| {
        view.iter().map(|(&key, value)| (key, value.0)).collect()
    })
}

mod hidden {
    use nitori_driver::id::Numbered;

    #[derive(Numbered)]
    pub struct Gauge(pub u32);
}

/// A component whose exported needs name it by a path that only this crate
/// can resolve (`hidden` is private): a composition, in another crate or in
/// this one under another name, has to read them through the exported aliases.
pub use hidden::Gauge;

#[derive(Numbered)]
pub struct GaugePart;

#[export_needs(export)]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Leaf> for Gauge {
    type BuildNeeds = List![];

    fn build<P: Pos>(
        start: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*start)
    }
}

#[export_needs(export)]
impl<O: Part<L, Args = ()>, L: PartList<L>> Component<O, L, Leaf> for Gauge {
    type Needs = Mut<self::hidden::Gauge>;
}

part! {
    pub impl<L> Part<L> for GaugePart {
        type Args = ();
        components [Leaf: [Gauge]];
    }
}

pub trait GaugeChoices: 'static {
    type Watch: nitori_driver::react::ReactionChoice;
}

pub struct ApplyGauge;
#[export_needs(export)]
impl Reaction<Changed> for ApplyGauge {
    type Needs = Mut<self::hidden::Gauge>;

    fn run<P: Pos>(gauge: View<'_, Self::Needs, P>, amount: u32) {
        gauge.0 += amount;
    }
}

#[derive(Numbered)]
pub struct WatchTag;
pub struct WatchGauge<C>(core::marker::PhantomData<C>);
impl<C> Numbered for WatchGauge<C> {
    type Number = <WatchTag as Numbered>::Number;
}

part! {
    pub impl<C: GaugeChoices, L> Part<L> for WatchGauge<C> {
        type Args = ();
        components [];
        reactions [Leaf: [Changed => ApplyGauge if C::Watch]];
    }
}

pub mod victim {
    use nitori_driver::{
        __private::calls::StillClock, composition, id::Numbered, nitori_hetero::List,
        structure::NodeKind,
    };

    #[derive(Numbered)]
    pub struct VictimRoot;

    impl NodeKind for VictimRoot {
        type Children = List![];
    }

    pub struct VictimQ;

    composition! {
        impl for VictimQ: VictimRoot, StillClock, ();
        parts [];
        views { pub VictimRootView for VictimRoot; }
    }
}
