//! To come. With [`helper::WORD`] it is the process that asks Windows for icons and thumbnails.
use mantel_files::pictures::helper;

fn main() {
    if helper::asked() {
        helper::run();
    }
}
