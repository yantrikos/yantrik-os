//! V4L2 capture (feature `camera`). The camera is opened by [`Camera::open`] and closed when the
//! value is dropped; nothing else in the crate holds the device. A frame is returned to the caller
//! as RGB bytes and is not kept here, written to disk or sent anywhere.

use crate::engine::Frame;
use std::sync::atomic::{AtomicBool, Ordering};
use v4l::buffer::Type;
use v4l::io::mmap::Stream as MmapStream;
use v4l::io::traits::CaptureStream;
use v4l::prelude::*;
use v4l::video::Capture;
use v4l::FourCC;

/// How long a wait for a frame lasts before `cancel` is looked at again.
const SLICE_MS: i32 = 50;

pub struct Camera {
    // Field order matters: the stream is dropped (and stops) before the device closes.
    stream: MmapStream<'static>,
    _dev: Box<Device>,
    w: usize,
    h: usize,
    fourcc: FourCC,
}

impl Camera {
    /// Opens `path` asking for `w`x`h` (MJPEG preferred, YUYV accepted). The driver may give a
    /// nearby size; frames are then resampled to the size asked for.
    pub fn open(path: &str, w: usize, h: usize) -> Result<Camera, String> {
        let dev = Box::new(Device::with_path(path).map_err(|e| format!("{path}: {e}"))?);
        let mut got = None;
        for cc in [b"MJPG", b"YUYV"] {
            let mut fmt = dev.format().map_err(|e| e.to_string())?;
            fmt.width = w as u32;
            fmt.height = h as u32;
            fmt.fourcc = FourCC::new(cc);
            if let Ok(f) = dev.set_format(&fmt) {
                if f.fourcc == FourCC::new(cc) {
                    got = Some(f);
                    break;
                }
            }
        }
        let fmt = got.ok_or("the camera offers neither MJPEG nor YUYV")?;
        // SAFETY: the device is boxed, so its address is stable for as long as the camera lives,
        // and `stream` is declared before `_dev` so it is dropped first.
        let dev_ref: &'static Device = unsafe { &*(dev.as_ref() as *const Device) };
        let stream = MmapStream::with_buffers(dev_ref, Type::VideoCapture, 4)
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(Camera {
            stream,
            _dev: dev,
            w,
            h,
            fourcc: fmt.fourcc,
        })
    }

    /// Waits for a frame in slices of [`SLICE_MS`], looking at `cancel` between them, so a camera
    /// that has stopped delivering cannot hold shutdown. `false`: cancelled before a frame came.
    fn wait(&self, cancel: &AtomicBool) -> Result<bool, String> {
        let fd = self._dev.handle().fd();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let mut p = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd, and a timeout, so this returns.
            let r = unsafe { libc::poll(&mut p, 1, SLICE_MS) };
            if r > 0 {
                if p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                    return Err("the camera went away".into());
                }
                return Ok(true);
            }
            if r < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return Err("waiting for the camera failed".into());
            }
        }
    }

    /// The next frame, as RGB at the size asked for; `None` if `cancel` was set first (a frame
    /// that arrived at the same moment is dropped unread).
    pub fn read(&mut self, cancel: &AtomicBool) -> Result<Option<Frame>, String> {
        if !self.wait(cancel)? {
            return Ok(None);
        }
        let (buf, _) = self.stream.next().map_err(|e| e.to_string())?;
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let rgb_img = if self.fourcc == FourCC::new(b"MJPG") {
            image::load_from_memory_with_format(buf, image::ImageFormat::Jpeg)
                .map_err(|e| e.to_string())?
                .to_rgb8()
        } else {
            // YUYV: the driver's size is the one it set; read it back from the byte count.
            let px = buf.len() / 2;
            let (dw, dh) = if px == self.w * self.h {
                (self.w, self.h)
            } else {
                return Err("a YUYV frame of an unexpected size".into());
            };
            let mut rgb = Vec::with_capacity(px * 3);
            for c in buf.chunks_exact(4) {
                let (y0, u, y1, v) = (
                    c[0] as f32,
                    c[1] as f32 - 128.0,
                    c[2] as f32,
                    c[3] as f32 - 128.0,
                );
                for y in [y0, y1] {
                    rgb.push((y + 1.402 * v).clamp(0.0, 255.0) as u8);
                    rgb.push((y - 0.344 * u - 0.714 * v).clamp(0.0, 255.0) as u8);
                    rgb.push((y + 1.772 * u).clamp(0.0, 255.0) as u8);
                }
            }
            image::RgbImage::from_raw(dw as u32, dh as u32, rgb).ok_or("bad YUYV frame")?
        };
        if rgb_img.width() as usize == self.w && rgb_img.height() as usize == self.h {
            return Ok(Some(Frame {
                w: self.w,
                h: self.h,
                rgb: rgb_img.into_raw(),
            }));
        }
        Ok(Some(crate::engine::fit(
            &image::DynamicImage::ImageRgb8(rgb_img),
            self.w,
            self.h,
        )))
    }
}
