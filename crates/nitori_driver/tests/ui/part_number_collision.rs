use nitori_driver::{
    component::{Part, part_args},
    id::{BNil, Numbered},
    nitori_hetero::{List, list},
};

struct Left;
struct Right;
impl Numbered for Left {
    type Number = BNil;
}
impl Numbered for Right {
    type Number = BNil;
}
impl<L> Part<L> for Left {
    type Args = u32;
}
impl<L> Part<L> for Right {
    type Args = u32;
}

fn main() {
    let _ = part_args::<Right, List![Left, Right]>(&list![11, 22]);
}
