//! Pure SDDL helpers. The lab's rule: while the values change, BUILTIN\Administrators
//! owns the key and holds full control, and every original ACE stays as it was.

use crate::error::{EffectError, Result};

/// Owner `BA` and the original DACL plus one `(A;CI;KA;;;BA)` ACE. Refuses an SDDL it
/// cannot rewrite safely: no owner, group or DACL, or a SACL.
pub fn admin_writable(original: &str) -> Result<String> {
    let unsupported = || EffectError::Sddl(original.to_string());
    let group_at = original.find("G:").ok_or_else(unsupported)?;
    if !original.starts_with("O:") || original.contains("S:") || !original.contains("D:") {
        return Err(unsupported());
    }
    Ok(format!("O:BA{}(A;CI;KA;;;BA)", &original[group_at..]))
}

/// True when the DACL carries the `AI` flag (auto-inherited). The flags sit between `D:` and the first ACE.
pub fn dacl_auto_inherited(sddl: &str) -> bool {
    sddl.find("D:").is_some_and(|at| {
        let flags = sddl[at + 2..].split('(').next().unwrap_or_default();
        flags.contains("AI")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = "O:S-1-5-21-1G:S-1-5-21-1D:PAI(A;;KA;;;SY)(A;CI;KR;;;BU)";

    #[test]
    fn admin_writable_takes_admin_owner_and_keeps_every_ace() {
        assert_eq!(
            admin_writable(ORIGINAL).expect("rewrite"),
            "O:BAG:S-1-5-21-1D:PAI(A;;KA;;;SY)(A;CI;KR;;;BU)(A;CI;KA;;;BA)"
        );
    }

    #[test]
    fn admin_writable_refuses_a_sacl_or_missing_parts() {
        assert!(admin_writable("O:BAG:SYS:(AU;SA;FA;;;WD)D:(A;;FA;;;SY)").is_err());
        assert!(admin_writable("O:BAD:(A;;FA;;;SY)").is_err());
    }

    #[test]
    fn auto_inherit_flag_is_read_from_the_dacl_flags_only() {
        assert!(dacl_auto_inherited(ORIGINAL));
        assert!(!dacl_auto_inherited("O:BAG:SYD:P(A;;FA;;;SY)"));
        assert!(!dacl_auto_inherited("O:BAG:SYD:(A;;FA;;;AI)"));
    }
}
