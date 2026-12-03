#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
    nitori_hetero::List,
    part,
    react::{Reaction, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Left;
#[derive(Numbered)]
struct Right;
#[derive(Numbered)]
struct Point<T>(PhantomData<T>);
impl<T: 'static> ReactionPoint for Point<T>
where
    Self: Numbered,
{
    type Payload<'a> = ();
}

struct Notify<T>(PhantomData<T>);

#[export_needs]
impl<T: 'static> Reaction<Point<T>> for Notify<T>
where
    Point<T>: Numbered,
{
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

impl Reaction<Point<Right>> for Notify<Left> {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Observer;
part! {
    impl<L> Part<L> for Observer {
        type Args = ();
        components [];
        reactions [Root: [Point<Right> => Notify<Left>]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Observer];
    views { RootView for Root; }
    scoped { [NotifyRight] on [Root] needs [Fire<Point<Right>>]; }
}

fn main() {}
