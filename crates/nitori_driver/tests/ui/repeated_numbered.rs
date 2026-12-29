macro_rules! owners {
    ($($module:ident),+) => {
        $(pub mod $module {
            #[derive(nitori_driver::id::Numbered)]
            pub struct Tag;
        })+
    }
}
owners!(left, right);

fn main() {}
