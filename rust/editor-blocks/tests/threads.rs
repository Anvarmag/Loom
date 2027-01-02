//! The bridge keeps an editor in a registry of objects that any thread may use.

use loom_editor_blocks::Editor;

#[test]
fn an_editor_can_be_kept_by_the_bridge() {
    fn kept<T: Send + Sync + 'static>() {}
    kept::<Editor>();
}
