//! Test-only: registers the counting allocator for this test binary. The
//! implementation lives in `nf-test-support`.

#[global_allocator]
static ALLOCATOR: nf_test_support::counting_alloc::CountingAlloc =
    nf_test_support::counting_alloc::CountingAlloc;

pub(crate) use nf_test_support::counting_alloc::assert_no_alloc;
