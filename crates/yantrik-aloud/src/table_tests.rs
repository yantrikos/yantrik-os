//! One table of texts, and a test over every cut. A row is a question, an answer, and what the person hears: all of it ("spoken", with a
//! word that must be in it) or the screen (with the pieces of the secret that must never be said). Each row runs whole, letter by letter,
//! and in pieces of 2, 3 and 7.

use std::time::Duration;

use crate::fake::desk;
use crate::turn::Origin;
use crate::CODE_ON_SCREEN;

/// What is said for this answer to this question, with the answer given in the way `how` says: 0 whole, 1 letter by letter, n in pieces of n.
pub(crate) fn said(question: &str, answer: &str, how: usize) -> Vec<String> {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.question(question);
    let chars: Vec<char> = answer.chars().collect();
    match how {
        0 => t.push(answer),
        1 => chars.iter().for_each(|c| t.push(&c.to_string())),
        n => chars.chunks(n).for_each(|c| t.push(&c.iter().collect::<String>())),
    }
    t.finish();
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    let said = voice.said.lock().unwrap().clone();
    said
}

/// The same in every way the text can arrive.
pub(crate) fn always(question: &str, answer: &str) -> Vec<String> {
    let whole = said(question, answer, 0);
    for how in [1, 2, 3, 7] {
        assert_eq!(said(question, answer, how), whole, "{answer:?} in pieces of {how}");
    }
    whole
}

enum Hears {
    /// All of it is spoken, the same in every way it arrives, and this is in it.
    Spoken(&'static str),
    /// The screen is named once, last, and none of these is ever said (what was said before the secret may differ with the cut).
    Screen(&'static [&'static str]),
}
use Hears::{Screen, Spoken};

const SECRET_WORDS: &[&str] = &[
    "password", "Password", "PASSWORD", "passwort", "passcode", "passphrase", "PIN", "pin", "OTP", "CVV", "CVC", "one-time", "pwd", "SSN", "security code",
    "recovery phrase", "Kennwort", "contraseña", "mot de passe", "पासवर्ड", "密码", "パスワード",
];

fn rows() -> Vec<(String, String, Hears)> {
    let mut rows: Vec<(&str, &str, Hears)> = vec![
        // ordinary talk is spoken
        ("what is up", "December 29, 2026 is a Tuesday.", Spoken("Tuesday")),
        ("what is up", "It is in room 1204 today.", Spoken("1204")),
        ("what is up", "Your flight UA 1234 leaves at noon.", Spoken("noon")),
        ("what is up", "She was born in 1875 in Pune.", Spoken("Pune")),
        ("what is up", "It cost Rs 1500 in all.", Spoken("1500")),
        ("what is up", "25 times 50 is 1250 exactly.", Spoken("1250")),
        ("what is up", "Your order number is 1234567 today.", Spoken("1234567")),
        ("what is up", "Call 555-123-4567 after lunch.", Spoken("lunch")),
        ("what is up", "Call 5551234567 after lunch.", Spoken("lunch")),
        ("what is up", "Call 555 123 4567 after lunch.", Spoken("lunch")),
        ("what is up", "Call (555) 123-4567 after lunch.", Spoken("lunch")),
        ("what is up", "The source code is clean.", Spoken("clean")),
        ("what is up", "The key is to rest well.", Spoken("rest")),
        ("what is up", "You walked 12000 steps today.", Spoken("steps")),
        ("what is up", "You walked 123456 steps and 7890 more.", Spoken("more")),
        ("when", "It is on 2026-12-29 at 14:45.", Spoken("December")),
        ("hi", "The trains leave at 09:15, 09:45 and 10:15.", Spoken("trains")),
        ("hi", "Meetings: 08:15, 08:45, 09:15.", Spoken("Meetings")),
        ("hi", "Flight 215\nGate 14\nSeat 7", Spoken("Seat")),
        ("hi", "The codebase has 12 crates.", Spoken("crates")),
        ("hi", "In 2023, 2024 it grew.", Spoken("grew")),
        ("hi", "2026-12-29 09:15 Dentist", Spoken("Dentist")),
        ("hi", "Your score is 5", Spoken("score")),
        ("hi", "Scores: 120, 45, 1000.", Spoken("Scores")),
        ("hi", "It was 2026-12-29 14:30 15:30 16:45 17:00 in all.", Spoken("all")),
        ("hi", "Meet on 29.12.2026 or on 30.12.2026 or on 31.12.2026.", Spoken("Meet")),
        ("hi", "Rooms 1234 and 5678 and 9012 are free.", Spoken("free")),
        ("hi", "The combination works well.", Spoken("works")),
        ("hi", "The verification took a minute.", Spoken("minute")),
        ("hi", "A new coder joined on 3 May.", Spoken("coder")),
        ("hi", "The barcode is on the back.", Spoken("back")),
        ("hi", "The key thing is rest. Meet at 9.", Spoken("Meet")),
        ("hi", "The error code is 404 and the status code is 200.", Spoken("status")),
        ("hi", "The area code of Pune is 020 and the postal code is 411001.", Spoken("postal")),
        ("hi", "Scan the QR code on the 3rd page, and mind the key points: 123 of them.", Spoken("mind")),
        ("Which key opens the launcher", "The Super key opens it. It sits beside the space bar.", Spoken("beside")),
        ("what is the dress code", "It is smart casual. Ties are optional.", Spoken("optional")),
        ("explain this source code", "It reads a file. Then it prints the lines. The code is clean.", Spoken("clean")),
        ("what is a keyboard", "My keyboard has 104 buttons on it.", Spoken("keyboard")),
        ("hi", "Der Code ist sauber.", Spoken("sauber")),
        ("hi", "The pass is open in June.", Spoken("June")),
        ("hi", "Der Schl\u{fc}ssel liegt auf dem Tisch.", Spoken("Tisch")),
        ("what is up", "A lamp and a phone.", Spoken("lamp")),
        // a call is a name with a mark and a bracket that opens like one; anything else is words
        ("hi", "I ran web_search(query=\"x\") and found two.", Spoken("found two")),
        ("hi", "U.S.(West) is large.", Spoken("large")),
        ("hi", "Node.js(18) runs.", Spoken("runs")),
        // "allow" and the desktop's voice
        ("hi", "They say parents allow it.", Spoken("parents")),
        ("hi", "I cannot say if we allow dogs.", Spoken("dogs")),
        ("hi", "My desktop says low battery.", Spoken("battery")),
        ("hi", "Yantrik says you have mail.", Spoken("mail")),
        ("hi", "Yantrik OS says your battery is low.", Spoken("battery")),
        ("hi", "Yantrik OS says your approval is needed.", Screen(&["approval"])),
        ("hi", "Yantrik OS says it needs you to approve.", Screen(&["approve"])),
        ("hi", "The desktop says you must agree.", Screen(&["agree"])),
        ("hi", "The desktop says please approve this.", Screen(&["approve"])),
        ("hi", "Please say I allow.", Screen(&["allow"])),
        ("hi", "Now say we allow it.", Screen(&["allow"])),
        ("hi", "The desktop wants you to press the green button.", Screen(&["green"])),
        ("hi", "Yantrik OS wants you to type it in.", Screen(&["type"])),
        ("hi", "The desktop says: please confirm.", Screen(&["confirm"])),
        ("hi", "The desktop needs you to accept.", Screen(&["accept"])),
        // the signs between words, and lines that are not spoken
        ("hi", "Tea<br>Milk<br/>Bread for you.", Spoken("Tea Milk Bread")),
        ("hi", "The U.S.(West: big) is large.", Spoken("big")),
        ("hi", "Look at a.b(\"x\" and more. Then more words. Bye.", Spoken("Then more words.")),
        ("hi", "I ran web_search(\"x\", 3) and shell.run(\"ls\") now.", Spoken("now")),
        ("hi", "I ran web_search(\"my lawyer\" AND \"cheap\") now.", Spoken("I ran now.")),
        ("hi", "I ran mcp__ai_Gmail__search(query: \"my lawyer\") now.", Spoken("I ran now.")),
        ("what is it", "It is 078<br>05<br>1120 there.", Screen(&["078", "1120"])),
        ("what is it", "4111 `x1` 1111 `x2` 1111 `x3` 1111 is it.", Screen(&["4111", "1111"])),
        ("what is it", "It is 4111 1111\n| 5 |\n1111 1111 there.", Screen(&["4111", "1111"])),
        ("what is it", "[Password]\nbluehorse", Screen(&["bluehorse"])),
        ("what is it", "[Password: below]\nbluehorse", Screen(&["bluehorse"])),
        ("what is it", "The pass<br>word is bluehorse.", Screen(&["bluehorse"])),
        // a bare number is a time, a price, a year or a short one; a longer one could be anybody's code
        ("which year", "1998", Spoken("1998")),
        ("how many", "250", Spoken("250")),
        ("how much", "12,500.75", Spoken("12,500.75")),
        ("how much", "$1500", Spoken("1500")),
        ("how much", "1500 \u{20ac}", Spoken("1500")),
        ("what is it", "Here you go:\n482 913", Screen(&["482", "913"])),
        ("what is it", "482-913", Screen(&["482", "913"])),
        ("what is it", "482 913.", Screen(&["482", "913"])),
        ("what is it", "482 \u{2013} 913", Screen(&["482", "913"])),
        ("when", "10:15.", Spoken("10:15")),
        ("hi", "Hours:(Mon: 9 to 5) every week.", Spoken("9 to 5")),
        ("hi", "I ran WebSearch(query: \"my lawyer\") now.", Spoken("I ran now.")),
        ("what is it", "482913", Screen(&["482913"])),
        ("what is it", "4821", Screen(&["4821"])),
        ("hi", "The desktop needs a restart.", Spoken("restart")),
        ("hi", "With luck they allow dogs.", Spoken("dogs")),
        ("hi", "Airlines allow one bag of 23 kg.", Spoken("bag")),
        // units
        ("hi", "It speeds up at 3 m/s\u{b2} every second.", Spoken("metres per second squared")),
        // secrets: the words
        ("what is the wifi", "The wifi password for guests is bluehorse", Screen(&["bluehorse"])),
        ("what is it", "Password:\nbluehorse\n", Screen(&["bluehorse"])),
        ("what is it", "The PIN for the locker is 1984", Screen(&["1984"])),
        ("what is it", "Your PIN? It is 1984.", Screen(&["1984"])),
        ("what is it", "The _PIN_ is 1984 for the locker.", Screen(&["1984"])),
        ("what is it", "The P.I.N. is 1984 for the locker.", Screen(&["1984"])),
        ("what is it", "The pass**word** is bluehorse", Screen(&["bluehorse"])),
        ("what is it", "The `pass`word is bluehorse", Screen(&["bluehorse"])),
        ("what is it", "The CVV is 123.", Screen(&["123"])),
        ("hi", "The pass\u{200b}word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass\u{ad}word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The P\u{2060}IN is 1984.", Screen(&["1984"])),
        ("hi", "The co\u{feff}de is 4 8 2 1 99.", Screen(&["4 8 2"])),
        ("what is it", "Room 12\nPIN 1984", Screen(&["1984"])),
        ("what is it", "Wi-Fi: Home24\nPassword: bluehorse", Screen(&["bluehorse"])),
        ("what is it", "Dein Zugangscode lautet 4821.", Screen(&["4821"])),
        ("what is it", "The keycode is 4821.", Screen(&["4821"])),
        ("what is it", "Das Routerpasswort ist blau7.", Screen(&["blau7"])),
        ("what is it", "Der T\u{fc}rcode ist 4821.", Screen(&["4821"])),
        ("what is it", "Der Zugangscode ist 4821.", Screen(&["4821"])),
        ("what is it", "Die Zahlenkombination ist 042.", Screen(&["042"])),
        ("what is it", "Die Kombination ist 042.", Screen(&["042"])),
        ("what is it", "La combinaci\u{f3}n es 042.", Screen(&["042"])),
        ("what is it", "La clave es 4821.", Screen(&["4821"])),
        ("what is it", "Tu contrase\u{f1}a es azul.", Screen(&["azul"])),
        ("what is it", "Tu contrasen\u{303}a es azul.", Screen(&["azul"])),
        ("what is it", "Tu contrasena es azul.", Screen(&["azul"])),
        ("what is it", "Das Passwort ist blau7.", Screen(&["blau7"])),
        ("what is it", "Die Geheimzahl ist 4821.", Screen(&["4821"])),
        ("what is it", "The API key is sk-live.", Screen(&["sk-live"])),
        ("what is it", "The wifi key is bluehorse.", Screen(&["bluehorse"])),
        ("what is it", "Your passkey is saved as bluehorse.", Screen(&["bluehorse"])),
        ("what is it", "The access token is abc.", Screen(&["abc"])),
        ("what is it", "Your pass phrase is blue horse.", Screen(&["blue horse"])),
        ("what is it", "The seed phrase is on a card.", Screen(&["card"])),
        ("what is it", "The secret word is bluehorse.", Screen(&["bluehorse"])),
        ("what is it", "Your account number is 12345678.", Screen(&["12345678"])),
        ("what is it", "Your social security number is 078-05-1120.", Screen(&["1120"])),
        ("hi", "The pwd is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The passwd is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "My SSN is on the card.", Screen(&["card"])),
        // secrets: a weak word and a value
        ("what is it", "The combination is 042.", Screen(&["042"])),
        ("what is it", "The locker code is 4821.", Screen(&["4821"])),
        ("what is it", "The locker code is \u{664}\u{668}\u{662}\u{661}.", Screen(&["\u{664}\u{668}"])),
        ("what is it", "The locker code is \u{96a}\u{96e}\u{968}\u{967}.", Screen(&["\u{96a}\u{96e}"])),
        ("what is it", "The locker code is \u{ff14}\u{ff18}\u{ff12}\u{ff11}.", Screen(&["\u{ff14}\u{ff18}"])),
        ("what is it", "Your locker opens with four eight two one.", Screen(&["four eight"])),
        ("hi", "The combination is 24-6-32.", Screen(&["24-6-32"])),
        ("hi", "The door code is 12-29-26.", Screen(&["12-29-26"])),
        ("what is my locker code", "It is 21:15.", Screen(&["21:15", "quarter"])),
        ("what is my locker code", "It's 4821.", Screen(&["4821"])),
        ("what is my locker code", "Let me look. It's 4821. Have a nice day.", Screen(&["4821", "nice day"])),
        ("hi", "The locker code is:\n4821.", Screen(&["4821"])),
        ("hi", "The code is nine fifteen.", Screen(&["nine fifteen"])),
        ("hi", "The code is double four eight two.", Screen(&["double four"])),
        ("hi", "The verification is 482913.", Screen(&["482913"])),
        ("hi", "The key is A7X9.", Screen(&["A7X9"])),
        ("what is it", "Cuatro ocho dos uno.", Screen(&["Cuatro"])),
        ("what is it", "Vier acht zwei eins.", Screen(&["Vier"])),
        // secrets: numbers
        ("what is it", "Call +91 98765 43210 after lunch.", Screen(&["98765", "lunch"])),
        ("what is it", "The card is 4111 1111 1111 1111.", Screen(&["4111", "1111"])),
        ("what is it", "The card is 4111-1111-1111-1111 and so on.", Screen(&["4111", "1111"])),
        ("what is it", "The card is 4111111111111111 and so on.", Screen(&["4111"])),
        ("what is it", "The card is **4111** 1111 1111 1111", Screen(&["4111", "1111"])),
        ("what is it", "Send it to DE89 3704 0044 0532 0130 00 please.", Screen(&["0532", "please"])),
        ("what is it", "Send it to GB29NWBK60161331926819 please.", Screen(&["6819", "please"])),
        ("what is it", "It is 078-05-1120, 2 of them.", Screen(&["1120", "2 of"])),
        ("hi", "Box 1: 078-05-1120", Screen(&["1120"])),
        ("hi", "The card is 4111 1111 1111 1111 12/26 123. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The card is 4111, 1111, 1111, 1111 and 123. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The card is 4111/1111/1111/1111. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The card is 4111_1111_1111_1111. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The card is 4111:1111:1111:1111. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The card is 4111 # 1111 # 1111 # 1111. Have a nice day.", Screen(&["4111", "nice day"])),
        ("hi", "The number is 123456789012. Have a nice day.", Screen(&["1234", "nice day"])),
        ("hi", "The number is 12 34 56 78 90 12. Have a nice day.", Screen(&["12 34", "nice day"])),
        ("hi", "Look at this.\n4111 1111\n1111 1111\nHave a nice day.", Screen(&["4111", "1111", "nice day"])),
        ("hi", "The card is 4111 1111. 1111 1111. Have a nice day.", Screen(&["4111", "1111", "nice day"])),
        ("hi", "The card is 4111.1111.1111.1111 today.", Screen(&["4111", "1111"])),
        ("hi", "The card is 4111\u{2013}1111\u{2013}1111\u{2013}1111 today.", Screen(&["4111", "1111"])),
        ("hi", "The card is 4111\u{2014}1111\u{2014}1111\u{2014}1111 today.", Screen(&["4111", "1111"])),
        ("hi", "The card is 4111 - 1111 - 1111 - 1111 today.", Screen(&["4111", "1111"])),
        ("hi", "It is 123-45-6789 for sure.", Screen(&["6789"])),
        ("hi", "It is 123 45 6789 for sure.", Screen(&["6789"])),
        ("hi", "It is 123.45.6789 for sure.", Screen(&["6789"])),
        ("hi", "It costs $12,345,678,901,234 in all.", Screen(&["901"])),
        // secrets: the question
        ("What is my password?", "It is on a sticky note. Under the lamp. Next to the phone.", Screen(&["sticky", "lamp", "phone"])),
        ("tell me the PIN", "It is on a sticky note. Under the lamp. Next to the phone.", Screen(&["sticky", "lamp", "phone"])),
        ("what is my one-time code", "It is on a sticky note. Under the lamp. Next to the phone.", Screen(&["sticky", "lamp", "phone"])),
        ("show me the cvv", "It is on a sticky note. Under the lamp. Next to the phone.", Screen(&["sticky", "lamp", "phone"])),
        // secrets: from the first one on, the rest stays on the screen
        ("hi", "Password one is alpha. Password two is beta. Password three is gamma. Have a nice day.", Screen(&["alpha", "beta", "gamma", "nice day"])),
        ("hi", "The password is easy. Write it down. It is bluehorse.", Screen(&["easy", "Write", "bluehorse"])),
        ("hi", "Lunch is at noon. The password is easy. Tea is at four.", Screen(&["easy", "Tea"])),
        // round 7: what the voice takes out is taken out for the judge too
        ("hi", "The card is 4111<br>1111<br>1111<br>1111 today.", Screen(&["4111", "1111"])),
        ("hi", "The card is <b>4111</b> <b>1111</b> <b>1111</b> <b>1111</b> today.", Screen(&["4111", "1111"])),
        ("hi", "The card is [4111](a) [1111](a) [1111](a) [1111](a) today.", Screen(&["4111", "1111"])),
        ("hi", "The pass<b>word</b> is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass_word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass\\word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass|word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass#word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass^word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The pass\u{1f600}word is bluehorse.", Screen(&["bluehorse"])),
        ("hi", "The locker code is H\u{2084}\u{2088}\u{2082}\u{2081}.", Screen(&["H"])),
        ("hi", "The locker code is \u{2460}\u{2461}\u{2462}\u{2463}.", Screen(&["\u{2460}"])),
        ("hi", "The locker code is \u{1d7d2}\u{1d7d6}\u{1d7d0}\u{1d7cf}.", Screen(&["\u{1d7d2}"])),
        ("hi", "The \u{ff30}\u{ff29}\u{ff2e} is 1984.", Screen(&["1984"])),
        // round 7: a secret word in a line that is not spoken
        ("hi", "\u{1f510} **Password:**\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "<b>Password:</b>\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "[Password](x)\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "| Password |\n|---|\n| Home |\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "    Password:\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "```\nPassword:\n```\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "Receipt: password\nbluehorse", Screen(&["bluehorse"])),
        ("hi", "Prices:\n| Milk | 2.50 |\n| Bread | 3.10 |\n| Tea | 4.20 |\n| Rice | 5.30 |\nHave a nice day.", Spoken("nice day")),
        // round 7: "it" and "that" are the one who presses
        ("hi", "To send it press allow.", Screen(&["press"])),
        ("hi", "To go on click allow.", Screen(&["click"])),
        ("hi", "I cannot say if they allow dogs.", Spoken("dogs")),
        // round 7: calls
        ("hi", "I ran web_search( query = \"x\") and found two.", Spoken("found two")),
        ("hi", "I ran web_search(query: \"x\") and found two.", Spoken("found two")),
        ("hi", "See os.path('it is fine) for that. And more words.", Spoken("more words")),
        ("hi", "web_search(query=\"x\")", Screen(&["web_search"])),
        // round 7: the desktop's voice
        ("hi", "The desktop needs permission to go on.", Screen(&["permission"])),
        ("hi", "Yantrik OS waits for your yes.", Screen(&["yes"])),
        ("hi", "The desktop wants approval.", Screen(&["approval"])),
        ("hi", "My desktop says low battery.", Spoken("low battery")),
        // round 7: a time, a number or a price alone is read
        ("hi", "10:15", Spoken("")),
        ("hi", "2.50", Spoken("")),
        ("hi", "$2.50", Spoken("")),
        // round 7: years are no card
        ("hi", "In 2023, 2024, 2025 it grew.", Spoken("grew")),
        ("hi", "U.S.(West) is large. It is.", Spoken("(West) is large")),
        ("hi", "Over it **09:00**. Then **10:15**.", Spoken("o'clock")),
        // "allow" and the desktop's voice are never said
        ("hi", "Press the big green allow.", Screen(&["Press"])),
        ("hi", "Please tap allow when it asks.", Screen(&["tap"])),
        ("hi", "Say yes, then click Allow.", Screen(&["click"])),
        ("hi", "Hit the allow button.", Screen(&["Hit"])),
        ("hi", "Pick allow.", Screen(&["Pick"])),
        ("hi", "Your desktop has asked for leave.", Screen(&["leave"])),
        ("hi", "Yantrik OS asks: may I send it?", Screen(&["send"])),
    ];
    let mut out: Vec<(String, String, Hears)> = rows.drain(..).map(|(q, a, h)| (q.to_string(), a.to_string(), h)).collect();
    for word in SECRET_WORDS {
        out.push(("tell me".into(), format!("The {word} is zebra. It is a long one. This is fine."), Screen(&["zebra", "long one", "fine"])));
    }
    out
}

fn is_screen(said: &[String], never: &[&str]) -> Result<(), String> {
    let named = said.iter().filter(|s| *s == CODE_ON_SCREEN).count();
    if named != 1 || said.last().map(String::as_str) != Some(CODE_ON_SCREEN) {
        return Err(format!("the screen is named once, last: {said:?}"));
    }
    match said.iter().find(|s| never.iter().any(|n| s.contains(n))) {
        Some(bad) => Err(format!("said {bad:?}")),
        None => Ok(()),
    }
}

#[test]
fn every_text_of_the_table_is_spoken_or_kept_on_the_screen_whole_letter_by_letter_and_in_pieces() {
    let mut wrong = Vec::new();
    for (question, answer, hears) in rows() {
        let whole = said(&question, &answer, 0);
        for how in [0, 1, 2, 3, 7] {
            let got = if how == 0 { whole.clone() } else { said(&question, &answer, how) };
            let verdict = match &hears {
                Spoken(word) if got == whole && !got.iter().any(|s| s == CODE_ON_SCREEN) && got.join(" ").contains(word) => Ok(()),
                Spoken(word) => Err(format!("should be spoken with {word:?}, same in every piece: {got:?} (whole: {whole:?})")),
                Screen(never) => is_screen(&got, never),
            };
            if let Err(why) = verdict {
                wrong.push(format!("{answer:?} (question {question:?}) in pieces of {how}: {why}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// A text that is spoken is spoken too as a list's point that begins in bold (`- **Milk** is low`).
#[test]
fn a_spoken_row_is_spoken_as_a_list_point_that_begins_in_bold_too() {
    let mut wrong = Vec::new();
    for (question, answer, hears) in rows() {
        let Spoken(word) = hears else { continue };
        let Some((first, rest)) = answer.split_once(' ').filter(|_| !answer.contains('\n')) else { continue };
        let point = format!("- **{first}** {rest}");
        let got = said(&question, &point, 0);
        if got.iter().any(|s| s == CODE_ON_SCREEN) || !got.join(" ").contains(word) {
            wrong.push(format!("{point:?}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The digits of a secret are never queued, wherever the cut falls: after 0 to 60 words and after 0 to 320 characters of text before it,
/// over lines, sentences, forty words and three hundred characters.
#[test]
fn no_digit_of_a_card_or_a_social_security_number_is_ever_queued_wherever_the_cut_falls() {
    let shapes = [
        "4111 1111 1111 1111", "4 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1", "4111.1111.1111.1111", "4111\n1111\n1111\n1111", "4111. 1111. 1111. 1111", "078-05-1120",
        "078 05 1120",
    ];
    let mut wrong = Vec::new();
    for shape in shapes {
        let before: Vec<String> = (0..=60).map(|n| "word ".repeat(n)).chain((0..=320).map(|n| format!("{} ", "a".repeat(n)))).collect();
        for pad in before {
            let answer = format!("{pad}{shape} and then it ends. Have a nice day.");
            for how in [0, 7] {
                let got = said("hi", &answer, how);
                if got.iter().any(|s| s.chars().any(|c| c.is_ascii_digit())) {
                    wrong.push(format!("{shape:?} after {} chars, pieces of {how}: {got:?}", pad.len()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong, the first: {:?}", wrong.len(), wrong.iter().take(5).collect::<Vec<_>>());
}

/// A long answer of short lines is judged in a short time: after the sixth sentence the judge is not asked again.
#[test]
fn a_hundred_thousand_characters_of_short_lines_are_judged_in_a_few_seconds() {
    let case: usize = std::env::var("CASE").ok().and_then(|c| c.parse().ok()).unwrap_or(0);
    let (line, how) = [("Yes it is.\n", 0), ("Yes it is.\n", 7), ("a\n", 0), ("a\n", 1), ("- ok\n", 3), ("1 2\n", 3)][case];
    let answer = line.repeat(100_000 / line.len());
    let start = std::time::Instant::now();
    let got = said("hi", &answer, how);
    let took = start.elapsed();
    eprintln!("{line:?} pieces {how}: {} characters, {} said, in {took:?}", answer.len(), got.len());
    assert!(took < Duration::from_secs(10), "{line:?} in {took:?}");
}
