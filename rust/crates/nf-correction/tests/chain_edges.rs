//! The per-branch headroom record the desktop reads from the whole chain.

use nf_correction::ChainHeadroom;

#[test]
fn heard_branch_follows_the_bypass_state() {
    let headroom = ChainHeadroom {
        active_db: -3.5,
        bypass_db: -1.25,
    };
    assert_eq!(headroom.heard_db(false), -3.5);
    assert_eq!(headroom.heard_db(true), -1.25);
}

#[test]
fn default_headroom_is_unity_on_both_branches() {
    let headroom = ChainHeadroom::default();
    assert_eq!(headroom.heard_db(false), 0.0);
    assert_eq!(headroom.heard_db(true), 0.0);
}
