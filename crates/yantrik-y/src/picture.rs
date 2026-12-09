//! The picture the compositor sends: a sealed memory file, read once and closed.

use crate::flow::Picture;
use crate::PICTURE_MOST;

/// A picture the compositor sent: a sealed memory file of `stride * height` bytes. Read and
/// closed here; `None` for a size the protocol would never send or a short file.
pub(crate) fn read_picture(
    fd: std::os::fd::OwnedFd,
    width: u32,
    height: u32,
    stride: u32,
) -> Option<Picture> {
    use std::io::Read;
    if width == 0
        || height == 0
        || width > PICTURE_MOST
        || height > PICTURE_MOST
        || stride < width.checked_mul(4)?
        || stride > PICTURE_MOST * 4
    {
        return None;
    }
    let size = (stride as usize).checked_mul(height as usize)?;
    let mut bytes = Vec::with_capacity(size);
    std::fs::File::from(fd)
        .take(size as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == size).then_some(Picture {
        width,
        height,
        stride,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};
    use std::os::fd::OwnedFd;

    fn file_with(len: usize) -> OwnedFd {
        let mut f = tempfile_in_tmp();
        f.write_all(&vec![7u8; len]).unwrap();
        f.rewind().unwrap();
        f.into()
    }

    fn tempfile_in_tmp() -> std::fs::File {
        let path = std::env::temp_dir().join(format!(
            "yantrik-y-pic-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        f
    }

    #[test]
    fn a_picture_is_read_at_its_size_and_a_wrong_one_is_refused() {
        let p = read_picture(file_with(2 * 2 * 4), 2, 2, 8).unwrap();
        assert_eq!((p.width, p.height, p.bytes.len()), (2, 2, 16));
        assert!(read_picture(file_with(8), 2, 2, 8).is_none(), "short file");
        assert!(read_picture(file_with(16), 0, 2, 8).is_none());
        assert!(
            read_picture(file_with(16), 2, 2, 4).is_none(),
            "stride under a row"
        );
        assert!(
            read_picture(file_with(16), 4096, 2, 16384).is_none(),
            "larger than the protocol allows"
        );
    }
}
