//! Which disk the key is for: the LUKS UUID of the root, from `/etc/crypttab` (#2065). The shell and the initramfs program ask
//! the same function, so they name the same disk.

/// The root's name in crypttab, and the keyscript that asks for its password
/// (`deploy/yantrik-os/boot-unlock/local-bottom`, which reads the same line in the initramfs).
pub const ROOT: &str = "yantrik-root";
pub const KEYSCRIPT: &str = "/usr/lib/yantrik/boot-unlock/askpass";

/// The LUKS UUID of the root, when `crypttab` has the one line for it that asks for the key (`none`) by Yantrik's keyscript
/// and names the disk by `UUID=`. In lower case, as `cryptsetup luksUUID` prints it, which is what the initramfs derives with.
pub fn luks_uuid(crypttab: &str) -> Option<String> {
    // The root's lines are those that start with its name and a space, as `local-bottom` greps them; there is to be one.
    let mut lines = crypttab.lines().filter(|l| l.trim_start().strip_prefix(ROOT).is_some_and(|rest| rest.starts_with(char::is_whitespace)));
    let (line, another) = (lines.next()?, lines.next());
    if another.is_some() {
        return None;
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [_, device, key, options, ..] = fields[..] else { return None };
    if key != "none" || !options.split(',').any(|o| o.strip_prefix("keyscript=") == Some(KEYSCRIPT)) {
        return None;
    }
    let uuid = device.strip_prefix("UUID=")?.to_ascii_lowercase();
    canonical_uuid(&uuid).then_some(uuid)
}

/// 8-4-4-4-12 hexadecimal digits.
fn canonical_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests;
