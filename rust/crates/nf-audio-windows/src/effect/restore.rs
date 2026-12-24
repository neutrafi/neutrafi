//! Writing an output's FxProperties. Every write runs while BUILTIN\Administrators
//! can change the key, and the original owner and DACL are put back afterwards.

use crate::error::Result;
use crate::host::Host;
use crate::plan::{added_by_others, Plan};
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
    let restored = match host.read_values(key) {
        // `write` deleted the key.
        Ok(None) => Ok(()),
        _ => host.set_security(key, final_sddl, dacl_auto_inherited(final_sddl)),
    };
    let value = outcome?;
    restored?;
    Ok(value)
}

/// The output's own key, which holds its FxProperties. Administrators may not create a key
/// there: Windows 11 only lets them read it and set its values.
pub fn output_key(fx_key: &str) -> &str {
    fx_key
        .rsplit_once('\\')
        .map_or(fx_key, |(output, _)| output)
}

/// Creates an output's FxProperties. `output_sddl` is the owner and DACL of its [`output_key`].
pub fn create_fx<H: Host>(host: &mut H, key: &str, output_sddl: &str) -> Result<()> {
    with_writable(host, output_key(key), output_sddl, output_sddl, |host| {
        host.create_key(key)
    })
}

/// Deletes an FxProperties that setup created. With values that something else put in it, it
/// stays and keeps only those.
pub fn delete_created_fx<H: Host>(host: &mut H, key: &str) -> Result<()> {
    let Some(live) = host.read_values(key)? else {
        return Ok(());
    };
    let others = added_by_others(&live);
    let sddl = host.security(key)?;
    with_writable(host, key, &sddl, &sddl, |host| {
        if others.is_empty() {
            host.delete_key_tree(key)
        } else {
            write_exact(host, key, &others)
        }
    })
}

/// Undoes [`create_fx`], also one that stopped half-way.
pub fn undo_create_fx<H: Host>(host: &mut H, key: &str, output_sddl: &str) -> Result<()> {
    let deleted = delete_created_fx(host, key);
    let output = output_key(key);
    if host.security(output)? != output_sddl {
        host.set_security(output, output_sddl, dacl_auto_inherited(output_sddl))?;
    }
    deleted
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
