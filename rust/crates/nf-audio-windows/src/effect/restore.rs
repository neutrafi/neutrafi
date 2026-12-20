//! Writing an output's FxProperties. Every write runs while BUILTIN\Administrators
//! can change the key, and the original owner and DACL are put back afterwards.

use crate::error::Result;
use crate::host::Host;
use crate::plan::Plan;
use crate::sddl::{admin_writable, dacl_auto_inherited};
use crate::value::{find, RegValue};

/// Runs `write` while `key` is writable by Administrators, then sets `final_sddl`.
/// The final SDDL is restored even when `write` fails; the first error is returned.
pub fn with_writable<H: Host, T>(
    host: &mut H,
    key: &str,
    base_sddl: &str,
    final_sddl: &str,
    write: impl FnOnce(&mut H) -> Result<T>,
) -> Result<T> {
    let temporary = admin_writable(base_sddl)?;
    host.take_ownership(key)?;
    let outcome = host
        .set_security(key, &temporary, false)
        .and_then(|()| write(host));
    let restored = host.set_security(key, final_sddl, dacl_auto_inherited(final_sddl));
    let value = outcome?;
    restored?;
    Ok(value)
}

/// Makes the key's values exactly `values`: writes each one, deletes the rest.
pub fn write_exact<H: Host>(host: &mut H, key: &str, values: &[RegValue]) -> Result<()> {
    if let Some(current) = host.read_values(key)? {
        for value in current
            .iter()
            .filter(|value| find(values, &value.name).is_none())
        {
            host.delete_value(key, &value.name)?;
        }
    }
    for value in values {
        host.set_value(key, value)?;
    }
    Ok(())
}

/// Puts an output's FxProperties back: values, owner and DACL.
pub fn restore_output<H: Host>(
    host: &mut H,
    key: &str,
    values: &[RegValue],
    sddl: &str,
) -> Result<()> {
    let current = host.security(key)?;
    with_writable(host, key, &current, sddl, |host| {
        write_exact(host, key, values)
    })
}

/// Applies one output's plan: deletes first, then writes.
pub fn apply_plan<H: Host>(host: &mut H, key: &str, sddl: &str, plan: &Plan) -> Result<()> {
    with_writable(host, key, sddl, sddl, |host| {
        for name in &plan.deletes {
            host.delete_value(key, name)?;
        }
        for value in &plan.writes {
            host.set_value(key, value)?;
        }
        Ok(())
    })
}
