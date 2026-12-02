//! Return shapes of scoped tree needs.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Wake, Waker},
};

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, ComponentView, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{At, EachChild, Members, Mut, OwnAddress, OwnKey, Pos, Ref, SingleView, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{AtMostOne, KeyAddress, NodeKind, SlotVec},
};

struct CountAllocations;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

fn count_allocation() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get().map(|n| n + 1)));
}

// The wrapper preserves the system allocator's allocation contracts.
unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        // SAFETY: the caller supplied the system allocator's required layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        // SAFETY: the caller supplied the system allocator's required layout.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: all allocations and layouts are forwarded to the same allocator.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_allocation();
        // SAFETY: the system allocator allocated the original block.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn without_allocations<T>(f: impl FnOnce() -> T) -> T {
    ALLOCATIONS.set(Some(0));
    let output = f();
    let allocations = ALLOCATIONS.replace(None);
    assert_eq!(allocations, Some(0));
    output
}

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<OptionalChild>, SlotVec<u32, Leaf>];
    type Request = Add;
    type Handler = AddNodes;
}

#[derive(Numbered)]
struct OptionalChild;
impl NodeKind for OptionalChild {
    type Children = List![];
    type Start = u32;
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
    type Start = u32;
}

enum Add {
    Optional(u32),
    Leaf(u32, u32),
}

struct AddNodes;
#[export_needs]
impl HandleRequest<Root, u8> for AddNodes {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, u8>>(mut edit: Edit<'_, Root, P>, add: Add) {
        match add {
            Add::Optional(value) => edit.add::<OptionalChild, _>((), value).unwrap(),
            Add::Leaf(key, value) => edit.add::<Leaf, _>(key, value).unwrap(),
        }
    }

    fn undelivered(_: Add, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootMark], OptionalChild: [OptionalValue], Leaf: [LeafValue]];
    }
}

#[derive(Numbered)]
struct RootMark(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for RootMark {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(41)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for RootMark {}

macro_rules! value_at {
    ($component:ident, $kind:ident) => {
        #[derive(Numbered)]
        struct $component(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $component {
            fn build<P: Pos>(
                value: &mut u32,
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(*value)
            }
        }
    };
}
value_at!(OptionalValue, OptionalChild);
value_at!(LeafValue, Leaf);

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, OptionalChild> for OptionalValue {}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Leaf> for LeafValue {
    type Needs = List![
        Under<RootMark, Ref<OptionalValue>>,
        OwnKey<u32>,
        OwnAddress<KeyAddress<Root, Leaf>>,
    ];

    fn wake<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>) {
        let ComponentView {
            state,
            needs: list_pat![optional, key, address],
        } = view;
        assert_eq!(address, leaf_at(key));
        state.0 += optional.iter().map(|(_, node)| node.0).sum::<u32>() + key;
    }
}

struct Q;

fn leaf_at(key: u32) -> KeyAddress<Root, Leaf> {
    KeyAddress::child::<Leaf, _>(key)
}

fn select_leaf(
    _: &nitori_driver::call::RootMut<'_, Q>,
    _: &nitori_driver::structure::KeyRoute<Root>,
) -> KeyAddress<Root, Leaf> {
    leaf_at(3)
}
composition! {
    impl for Q: Root, StillClock, u8;
    parts [Fields];
    views {
        RootView for Root;
        OptionalView for OptionalChild under Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: AddNodes];
    locators {
        [RootMark] on [Root] => |_root, _from| KeyAddress::here();
        [LeafValue] on [Leaf] => select_leaf;
    }
    scoped {
        shapes [Shapes] on [Root]
            needs [List![Under<RootMark, Ref<RootMark>>, Under<RootMark, Ref<OptionalValue>>]];
        single [ReadSingle] on [Root] needs [Under<RootMark, Ref<RootMark>>];
        optional [ReadOptional] on [Root] needs [Under<RootMark, Ref<OptionalValue>>];
        nested_optional [ReadNested] on [Root]
            needs [Under<RootMark, Under<OptionalValue, Ref<OptionalValue>>>];
        local_nested [LocalNested] on [Leaf] needs [
            List![Mut<LeafValue>, List![Ref<RootMark>, OwnKey<u32>]]
        ];
        below_key [BelowKey] on [Leaf] needs [
            List![Under<RootMark, Ref<OptionalValue>>, OwnKey<u32>, OwnAddress<KeyAddress<Root, Leaf>>]
        ];
        located_leaf [LocatedLeaf] on [Leaf] needs [
            At<LeafValue, List![Mut<LeafValue>, OwnKey<u32>, OwnAddress<KeyAddress<Root, Leaf>>]>
        ];
        each_fixed [EachFixed] on [Root] needs [
            EachChild<RootMark, LeafValue, List![Under<RootMark, Ref<OptionalValue>>, OwnKey<u32>]>
        ];
        leaves [Leaves] on [Leaf] needs [Under<RootMark, Mut<LeafValue>>];
        both [Both] on [Root]
            needs [List![Under<RootMark, Mut<LeafValue>>, Under<RootMark, Mut<OptionalValue>>]];
        shared_root [SharedRoot] on [Leaf]
            needs [List![At<RootMark, Ref<RootMark>>, At<RootMark, Ref<RootMark>>]];
    }
}

fn add(driver: &mut Driver<Q>, add: Add) {
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), add));
        })
        .unwrap()
        .unwrap();
}

fn read_shapes(
    list_pat![root, optional]: List![SingleView<&RootMark>, Option<&OptionalValue>],
) -> (u32, Option<u32>) {
    (root.into_inner().0, optional.map(|value| value.0))
}

#[test]
fn zero_edge_and_unkeyed_routes_have_distinct_shapes() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    assert_eq!(
        driver
            .operate_named()
            .shapes(&KeyAddress::here(), read_shapes),
        Ok(Some((41, None)))
    );
    add(&mut driver, Add::Optional(17));
    assert_eq!(
        driver
            .operate_named()
            .shapes(&KeyAddress::here(), read_shapes),
        Ok(Some((41, Some(17))))
    );
}

#[test]
fn keyed_members_split_own_branch_and_share_a_reused_at_target() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(9, 90));
    add(&mut driver, Add::Leaf(3, 30));
    let at = KeyAddress::<Root, Root>::child::<Leaf, _>(3);
    add(&mut driver, Add::Optional(17));

    assert_eq!(
        driver
            .operate_named()
            .both(&KeyAddress::here(), |list_pat![leaves, optional]| {
                (leaves.len(), optional.map(|value| value.0))
            }),
        Ok(Some((2, Some(17))))
    );
    let split = driver.operate_named().leaves(&at, |mut leaves| {
        assert_eq!(leaves.keys().copied().collect::<Vec<_>>(), [9, 3]);
        let (mut own, other) = leaves.split_own();
        own.get_mut(&3).unwrap().0 += 5;
        (own.len(), other.len(), other.get(&9).unwrap().0)
    });
    assert_eq!(split, Ok(Some((1, 1, 90))));
    assert_eq!(
        driver
            .operate_named()
            .leaves(&at, |leaves| leaves.get(&3).unwrap().0),
        Ok(Some(35))
    );
    assert_eq!(
        without_allocations(|| driver
            .operate_named()
            .shared_root(&at, |list_pat![first, second]| {
                (first.0, core::ptr::eq(first, second))
            })),
        Ok(Some((41, true)))
    );
}

#[test]
fn single_and_optional_paths_do_not_allocate() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    let root = KeyAddress::here();

    assert_eq!(
        without_allocations(|| driver
            .operate_named()
            .single(&root, |view| view.into_inner().0)),
        Ok(Some(41)),
    );
    assert_eq!(
        without_allocations(|| driver
            .operate_named()
            .optional(&root, |view| view.map(|v| v.0))),
        Ok(Some(None)),
    );
    add(&mut driver, Add::Optional(17));
    assert_eq!(
        without_allocations(|| driver
            .operate_named()
            .optional(&root, |view| view.map(|v| v.0))),
        Ok(Some(Some(17))),
    );
    assert_eq!(
        without_allocations(|| {
            driver
                .operate_named()
                .nested_optional(&root, |view| view.map(|v| v.into_inner().0))
        }),
        Ok(Some(Some(17))),
    );
}

#[test]
fn loans_below_a_key_and_at_a_selected_sibling_do_not_allocate() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(9, 90));
    add(&mut driver, Add::Leaf(3, 30));
    add(&mut driver, Add::Optional(17));

    let from = leaf_at(9);
    assert_eq!(
        without_allocations(|| driver
            .operate_named()
            .below_key(&from, |list_pat![optional, key, address]| {
                (optional.map(|node| node.0), key, address)
            })),
        Ok(Some((Some(17), 9, leaf_at(9)))),
    );
    assert_eq!(
        without_allocations(|| driver.operate_named().located_leaf(
            &from,
            |list_pat![leaf, key, address]| {
                leaf.0 += 1;
                (leaf.0, key, address)
            }
        )),
        Ok(Some((31, 3, leaf_at(3)))),
    );
}

#[test]
fn each_child_fixed_projection_does_not_allocate() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(9, 90));
    add(&mut driver, Add::Leaf(3, 30));
    add(&mut driver, Add::Optional(17));

    assert_eq!(
        without_allocations(|| driver.operate_named().each_fixed(
            &KeyAddress::here(),
            |mut scope| {
                let mut total = 0;
                scope.for_each_mut(|&key, list_pat![optional, own_key]| {
                    assert_eq!(key, own_key);
                    total += key + optional.unwrap().0;
                });
                total
            }
        )),
        Ok(Some(46)),
    );
}

#[derive(Default)]
struct TestWaker(AtomicBool);

impl Wake for TestWaker {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn component_projection_below_a_key_does_not_allocate() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(9, 90));
    add(&mut driver, Add::Optional(17));
    let at = leaf_at(9);

    let signal = Arc::new(TestWaker::default());
    let waker = Waker::from(signal.clone());
    let mut cx = Context::from_waker(&waker);
    assert!(Pin::new(&mut driver).poll(&mut cx).is_pending());
    driver
        .operate(&at, |view| {
            view.wakes.wake(&ViewField::<LeafValue>::waker(&view), 0)
        })
        .unwrap();
    assert!(signal.0.load(Ordering::Relaxed));
    assert!(without_allocations(|| Pin::new(&mut driver).poll(&mut cx)).is_pending());
    assert_eq!(
        driver.operate(&at, |view| ViewField::<LeafValue>::field(&view).0),
        Ok(Some(116))
    );
}

#[test]
#[should_panic(
    expected = "At selector `select_leaf` plan `tree_needs::LocatedLeaf` for kind `tree_needs::Leaf`"
)]
fn selector_panic_names_the_locator_plan_and_kind() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(9, 90));
    let _ = driver.operate_named().located_leaf(&leaf_at(9), |_| ());
}

#[test]
fn nested_needs_keep_the_list_shape_for_local_fields() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    add(&mut driver, Add::Leaf(3, 30));
    assert_eq!(
        without_allocations(|| driver.operate_named().local_nested(
            &leaf_at(3),
            |list_pat![leaf, list_pat![root, key]]| {
                leaf.0 += root.0 + key;
                leaf.0
            }
        )),
        Ok(Some(74)),
    );
}
