//! The bot's key, a made-up one, is on no command line, in no error and in no log line. `curl` is a script here that writes down how it was
//! called and answers in the worst words: its own that name the key. A process of its own, since it changes `PATH`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use yantrik_chat::model::{ConversationRef, MediaRef, OutboundMessage};
use yantrik_chat::provider::ChatProvider;
use yantrik_chat::providers::telegram::TelegramProvider;

const SECRET: &str = "AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr";

#[test]
fn the_key_is_on_no_command_line_in_no_error_and_in_no_log_line() {
    let key = format!("123456:{SECRET}");
    let dir = std::env::temp_dir().join(format!("yantrik-key-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let curl = dir.join("curl");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> {0}/args\ncat >> {0}/stdin\nread -r mode < {0}/mode\ncase $mode in\n\
         no) echo '{{\"ok\":false,\"error_code\":401,\"description\":\"bot{1} is unknown\"}}';;\n\
         other) echo '{{\"ok\":false,\"error_code\":400,\"description\":\"bad /bot{1}/x\"}}';;\n\
         junk) echo '<html>/bot{1}/getMe';;\n\
         silent) echo 'could not resolve /bot{1}/' >&2; exit 6;;\nesac\n",
        dir.display(),
        key
    );
    std::fs::write(&curl, script).unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default()));

    let (errors, lines) = yantrik_log_catch::logged(|| {
        let mut errors = Vec::new();
        for mode in ["no", "other", "junk", "silent"] {
            std::fs::write(dir.join("mode"), format!("{mode}\n")).unwrap();
            let mut bot = TelegramProvider::new(key.clone(), "42".into());
            let file = MediaRef { provider: "telegram".into(), id: "f".into(), mime_type: None, size_bytes: None, filename: None };
            let all = [
                bot.bot_name().err(),
                bot.connect().err(),
                bot.poll().err(),
                bot.send(&ConversationRef::direct("telegram", "42"), &OutboundMessage::text("hello")).err(),
                bot.download_media(&file).err(),
            ];
            errors.extend(all.into_iter().map(|e| {
                let e = e.expect("it said no");
                format!("{e} {e:?}")
            }));
        }
        // And with no curl at all.
        std::env::set_var("PATH", "");
        errors.push(format!("{:?}", TelegramProvider::new(key.clone(), "42".into()).bot_name().unwrap_err()));
        errors
    });
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.lines().count() >= 20 && args.contains("--max-time"), "{args}");
    assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().contains(SECRET), "it goes in by the standard input");
    std::fs::remove_dir_all(&dir).unwrap();
    for what in errors.iter().chain(&lines).map(String::as_str).chain([args.as_str()]) {
        assert!(!what.contains(SECRET), "{what}");
    }
}
