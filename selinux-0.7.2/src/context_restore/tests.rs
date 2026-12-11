use serial_test::serial;

#[test]
#[serial]
fn context_restore_default() {
    use crate::label::back_end::{DB, File, Media, X};

    super::ContextRestore::<File>::default();
    super::ContextRestore::<Media>::default();
    super::ContextRestore::<X>::default();
    super::ContextRestore::<DB>::default();
}
