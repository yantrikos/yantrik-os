use super::*;

const UUID: &str = "0f0e1d2c-3b4a-4958-8776-655443322110";
const KEYSCRIPT: &str = "/usr/lib/yantrik/boot-unlock/askpass";

fn line(name: &str, device: &str, key: &str, options: &str) -> String {
    format!("{name} {device} {key} {options}\n")
}

fn good() -> String {
    line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,initramfs,keyscript={KEYSCRIPT}"))
}

/// The same lines `local-bottom` and its selftest accept and refuse: the one root line, the key asked for, by this keyscript.
#[test]
fn only_the_one_root_line_with_the_keyscript_names_a_disk() {
    assert_eq!(luks_uuid(&good()).as_deref(), Some(UUID));
    assert_eq!(luks_uuid(&format!("# a comment\n\n{}swap /dev/sda2 /dev/urandom swap\n", good())).as_deref(), Some(UUID));
    assert_eq!(luks_uuid(&format!("  yantrik-root\tUUID={UUID}\tnone\tluks,keyscript={KEYSCRIPT},discard\n")).as_deref(), Some(UUID));
    let shouted = line("yantrik-root", &format!("UUID={}", UUID.to_uppercase()), "none", &format!("luks,keyscript={KEYSCRIPT}"));
    assert_eq!(luks_uuid(&shouted).as_deref(), Some(UUID), "as cryptsetup prints it, in lower case");

    let refused: [(&str, String); 14] = [
        ("empty", String::new()),
        ("a key file beside the keyscript", line("yantrik-root", &format!("UUID={UUID}"), "/etc/keys/root.key", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("another keyscript", line("yantrik-root", &format!("UUID={UUID}"), "none", "luks,keyscript=/lib/cryptsetup/scripts/decrypt_keyctl")),
        ("no keyscript", line("yantrik-root", &format!("UUID={UUID}"), "none", "luks,initramfs")),
        ("a keyscript that only starts like it", line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}2"))),
        ("a keyscript in the name of an option", line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,xkeyscript={KEYSCRIPT}"))),
        ("two root lines", format!("{}{}", good(), good())),
        ("another name", line("yantrik-rooty", &format!("UUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a commented line", format!("# {}", good())),
        ("a device and no UUID", line("yantrik-root", "/dev/sda3", "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a partition's UUID, not the LUKS one", line("yantrik-root", &format!("PARTUUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a UUID that is not one", line("yantrik-root", "UUID=0f0e", "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("too few fields", "yantrik-root\n".into()),
        ("a UUID with a tail", line("yantrik-root", &format!("UUID={UUID}x"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
    ];
    for (why, text) in refused {
        assert_eq!(luks_uuid(&text), None, "{why}");
    }
}
