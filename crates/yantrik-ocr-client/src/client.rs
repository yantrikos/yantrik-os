//! A client of the reader for a caller that sends picture files and wants their lines.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::keeper::Keeper;
use crate::serving::serving;

/// One line of text found in a picture, and where (`x`, `y`, width, height in pixels).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub at: [i64; 4],
}

/// Why a picture was not read, by what a caller does about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The reader answered that it cannot read this picture (not a picture it can decode). Asking
    /// again will say the same.
    Unreadable(String),
    /// The reader stopped, or did not answer in time, while it had this picture. It may be this
    /// picture's doing; a caller counts tries per picture.
    Failed(String),
    /// No reader could be started: nothing to do with any one picture.
    Unavailable(String),
}

impl ReadError {
    fn of(why: String) -> ReadError {
        if why.starts_with(crate::keeper::COULD_NOT_READ) {
            ReadError::Unreadable(why[crate::keeper::COULD_NOT_READ.len()..].to_string())
        } else if crate::keeper::COULD_NOT_START.iter().any(|start| why.starts_with(start)) {
            ReadError::Unavailable(why)
        } else {
            ReadError::Failed(why)
        }
    }

    pub fn why(&self) -> &str {
        match self {
            ReadError::Unreadable(w) | ReadError::Failed(w) | ReadError::Unavailable(w) => w,
        }
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.why())
    }
}

/// How the reader process is started: the real one, or (in tests) any program that speaks its
/// protocol.
enum Start {
    Reader { bin: PathBuf, models: Option<PathBuf> },
    Program { program: PathBuf, args: Vec<String> },
}

/// The reader, started when first needed, kept running between pictures, and ended by
/// [`Client::stop`] (or by dropping the client).
pub struct Client {
    start: Start,
    keeper: Keeper,
    /// The reader runs at low priority (nice 10): it is for work nobody is waiting on.
    low: bool,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("low_priority", &self.low).finish_non_exhaustive()
    }
}

/// Where `yantrik-ocr` is: beside this program, where a release puts it; else the installed
/// desktop's. `None` when neither is there.
pub fn find_binary() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("yantrik-ocr")));
    beside.into_iter().chain([PathBuf::from("/opt/yantrik/bin/yantrik-ocr")]).find(|path| path.is_file())
}

impl Client {
    /// A client of the reader at [`find_binary`], with the models it finds for itself
    /// (`share/ocr` beside it, or the installed desktop's). `None` when there is no reader.
    pub fn find() -> Option<Client> {
        find_binary().map(|bin| Client::of(bin, None))
    }

    /// A client of the reader at `bin`, with its models in `models` when given.
    pub fn of(bin: PathBuf, models: Option<PathBuf>) -> Client {
        Client { start: Start::Reader { bin, models }, keeper: Keeper::new(), low: false }
    }

    /// A client of any program that answers the reader's protocol, one JSON line per request
    /// (a fake in a test).
    pub fn of_program(program: impl Into<PathBuf>, args: &[&str]) -> Client {
        Client { start: Start::Program { program: program.into(), args: args.iter().map(|a| a.to_string()).collect() }, keeper: Keeper::new(), low: false }
    }

    /// Start the reader at low priority: what is read here is not wanted this second.
    pub fn at_low_priority(mut self) -> Client {
        self.low = true;
        self
    }

    fn command(&self) -> Command {
        let mut cmd = self.command_plain();
        if self.low {
            use std::os::unix::process::CommandExt;
            // SAFETY: setpriority is async-signal-safe, and nothing else runs between fork and exec.
            unsafe {
                cmd.pre_exec(|| {
                    // A reader that cannot lower itself still reads: it is only less polite.
                    libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                    Ok(())
                });
            }
        }
        cmd
    }

    fn command_plain(&self) -> Command {
        match &self.start {
            Start::Reader { bin, models } => serving(bin, models.as_deref()),
            Start::Program { program, args } => {
                let mut cmd = Command::new(program);
                cmd.args(args);
                cmd
            }
        }
    }

    /// The lines of text in the picture at `image`, in reading order, reading nothing it has
    /// seen before into its memory (a picture is not a screen). An error says why it could not
    /// be read; a picture with no words is `Ok` and empty.
    pub fn read(&self, image: &Path, limit: Duration) -> Result<Vec<Line>, ReadError> {
        let request = serde_json::json!({ "image": image, "remember": false });
        let answer = self.keeper.ask(|| self.command(), &request, limit, self.keeper.epoch()).map_err(ReadError::of)?;
        Ok(lines(&answer))
    }

    /// End the reader now. The next [`Client::read`] starts another. Returns at once.
    pub fn stop(&self) {
        self.keeper.forget();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.keeper.forget();
    }
}

/// The lines of an answer, in the order the reader gave them (its reading order).
fn lines(answer: &serde_json::Value) -> Vec<Line> {
    let Some(found) = answer["lines"].as_array() else { return Vec::new() };
    found
        .iter()
        .filter_map(|line| {
            let text = line["text"].as_str()?.trim();
            let at = line["box"].as_array().map(|b| std::array::from_fn(|i| b.get(i).and_then(|n| n.as_i64()).unwrap_or(0))).unwrap_or([0; 4]);
            (!text.is_empty()).then(|| Line { text: text.to_string(), at })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake reader: a script that answers each request line with the lines in `$LINES`.
    fn fake(lines: &str) -> Client {
        let script = format!(
            r#"while read line; do id=${{line#*\"id\":}}; id=${{id%%[,\}}]*}}; echo "{{\"id\": $id, \"lines\": {lines}, \"pid\": $$}}"; done"#
        );
        Client::of_program("/bin/sh", &["-c", &script])
    }

    #[test]
    fn the_lines_come_back_in_the_order_the_reader_gave_them() {
        let client = fake(r#"[{\"text\": \"Pump 3\", \"box\": [1,2,3,4]}, {\"text\": \"  \", \"box\": [0,0,0,0]}, {\"text\": \"Total 41.20\", \"box\": [5,6,7,8]}]"#);
        let got = client.read(Path::new("/x.png"), Duration::from_secs(5)).expect("lines");
        assert_eq!(got, [Line { text: "Pump 3".into(), at: [1, 2, 3, 4] }, Line { text: "Total 41.20".into(), at: [5, 6, 7, 8] }]);
        client.stop();
    }

    #[test]
    fn a_picture_with_no_words_is_ok_and_empty() {
        let client = fake("[]");
        assert_eq!(client.read(Path::new("/x.png"), Duration::from_secs(5)), Ok(vec![]));
    }

    #[test]
    fn one_reader_answers_many_pictures_and_stop_ends_it() {
        let client = fake("[]");
        for _ in 0..3 {
            client.read(Path::new("/x.png"), Duration::from_secs(5)).expect("read");
        }
        client.stop();
        // After a stop the next read starts a new reader.
        client.read(Path::new("/x.png"), Duration::from_secs(5)).expect("read again");
    }

    #[test]
    fn a_reader_that_will_not_start_or_does_not_answer_is_an_error() {
        let missing = Client::of_program("/nonexistent/yantrik-ocr", &[]);
        let err = missing.read(Path::new("/x.png"), Duration::from_secs(5)).unwrap_err();
        assert!(matches!(&err, ReadError::Unavailable(w) if w.contains("could not start")), "{err:?}");
        let silent = Client::of_program("/bin/sh", &["-c", "exec sleep 30"]);
        let err = silent.read(Path::new("/x.png"), Duration::from_millis(200)).unwrap_err();
        assert!(matches!(&err, ReadError::Failed(w) if w.contains("did not finish")), "{err:?}");
    }

    #[test]
    fn a_low_priority_reader_runs_nicer() {
        let script = r#"while read line; do id=${line#*\"id\":}; id=${id%%[,\}]*}; echo "{\"id\": $id, \"lines\": [{\"text\": \"nice $(ps -o ni= -p $$)\", \"box\": [0,0,0,0]}]}"; done"#;
        let client = Client::of_program("/bin/sh", &["-c", script]).at_low_priority();
        let got = client.read(Path::new("/x.png"), Duration::from_secs(5)).expect("lines");
        assert_eq!(got[0].text.split_whitespace().collect::<Vec<_>>(), ["nice", "10"], "{got:?}");
    }

    #[test]
    fn the_readers_own_error_is_the_error() {
        let script = r#"while read line; do id=${line#*\"id\":}; id=${id%%[,\}]*}; echo "{\"id\": $id, \"error\": \"cannot open it\"}"; done"#;
        let client = Client::of_program("/bin/sh", &["-c", script]);
        let err = client.read(Path::new("/x.png"), Duration::from_secs(5)).unwrap_err();
        assert_eq!(err, ReadError::Unreadable("cannot open it".into()), "the reader's own answer is its own kind of error");
        // And the reader is still there for the next picture.
        assert!(matches!(client.read(Path::new("/y.png"), Duration::from_secs(5)), Err(ReadError::Unreadable(_))));
    }
}
