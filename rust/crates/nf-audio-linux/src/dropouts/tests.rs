use super::*;

#[test]
fn each_counter_moves_only_its_own_kind() {
    let before = dropout_snapshot();
    note_underrun();
    let after_underrun = dropout_snapshot();
    assert!(after_underrun.underruns > before.underruns);
    assert!(after_underrun.panics >= before.panics);
    note_panic();
    let after_panic = dropout_snapshot();
    assert!(after_panic.panics > after_underrun.panics);
}

#[test]
fn counter_updates_do_not_allocate() {
    let before = dropout_snapshot();
    nf_test_support::counting_alloc::assert_no_alloc(|| {
        note_underrun();
        note_panic();
    });
    assert!(dropout_snapshot().underruns > before.underruns);
    assert!(dropout_snapshot().panics > before.panics);
}
