//! Files is an ordinary AppWindow. The desktop owns the file jobs, clipboard,
//! navigation and yos surface even when this window is closed. Only this instance
//! gets the other end of the private, full-duplex socket passed as stdin.

use std::cell::{Cell, RefCell};
use std::io::{BufReader, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::mpsc;
use yantrik_app::{
    app::{App, Boot, Changed, Startup, WindowId},
    cx::{Cx, Inbound},
    effects::Effects,
    Refused,
};
use yantrik_ipc_contracts::files_window::{Action, Input, View};

mod view;

#[cfg(test)]
mod tests;

slint::include_modules!();
yantrik_app::window!(FilesApp);

pub struct Files;

pub struct Model {
    reader: RefCell<Option<UnixStream>>,
    output: mpsc::SyncSender<Input>,
    listing: Rc<Cell<u64>>,
    pending: RefCell<Option<Box<View>>>,
    rows: RefCell<view::Rows>,
}

impl App for Files {
    type Ui = FilesApp;
    type Model = Model;
    type Settings = ();
    type Command = Box<View>;
    const ID: &'static str = "files";
    const PUBLISH_SURFACE: bool = false;

    fn model(boot: &Boot) -> Result<Self::Model, Startup> {
        let unavailable = || Startup::new("Open Files from the desktop.");
        if boot.service || boot.for_mind {
            return Err(unavailable());
        }
        let fd = std::io::stdin()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|_| unavailable())?;
        let stream = UnixStream::from(fd);
        stream.peer_addr().map_err(|_| unavailable())?;
        let mut writer = stream.try_clone().map_err(|_| unavailable())?;
        let (output, rx) = mpsc::sync_channel::<Input>(128);
        std::thread::spawn(move || {
            for input in rx {
                if serde_json::to_writer(&mut writer, &input).is_err()
                    || writer.write_all(b"\n").is_err()
                {
                    break;
                }
            }
            let _ = writer.shutdown(Shutdown::Both);
        });
        Ok(Model {
            reader: RefCell::new(Some(stream)),
            output,
            listing: Rc::default(),
            pending: RefCell::default(),
            rows: RefCell::default(),
        })
    }

    fn wire(cx: &Cx<Self>) {
        let (stream, listing, output) =
            cx.read(|m| (m.reader.take(), m.listing.clone(), m.output.clone()));
        let Some(stream) = stream else { return };
        view::wire(&cx.ui(), move |action| {
            if listing.get() != 0 {
                send(&output, listing.get(), action);
            }
        });
        let post = cx.post();
        std::thread::spawn(move || {
            let frames =
                serde_json::Deserializer::from_reader(BufReader::new(stream)).into_iter::<View>();
            for frame in frames {
                let Ok(view) = frame else { break };
                if post.post(Inbound::Command(Box::new(view))).is_err() {
                    break;
                }
            }
            // Never leave the person's data on screen if the controller disappears.
            let _ = slint::quit_event_loop();
        });
    }

    fn update(model: &mut Model, view: Box<View>, fx: &mut Effects<Self>) -> Result<(), Refused> {
        model.pending.replace(Some(view));
        fx.changed("folder");
        Ok(())
    }

    fn render(ui: &FilesApp, _: WindowId, model: &Model, _: &Changed) {
        if let Some(view) = model.pending.take() {
            model.listing.set(view.listing);
            model.rows.borrow_mut().show(ui, *view);
            send(&model.output, model.listing.get(), Action::Displayed);
        }
    }
}

fn send(output: &mpsc::SyncSender<Input>, listing: u64, action: Action) {
    if output.try_send(Input { listing, action }).is_err() {
        // Stop accepting gestures if the desktop is no longer reading them.
        let _ = slint::quit_event_loop();
    }
}
