use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use crate::{Error, Result};

const LIMIT_MIB: u64 = 16;
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// 读取 UTF-8（可带 BOM）文本。返回值不含 BOM；其他编码报错而不是替换字符。
pub fn read_document(path: &Path) -> Result<String> {
    let read_error = |source: io::Error| Error::Read {
        path: path.to_owned(),
        source,
    };
    let limit = LIMIT_MIB * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(read_error)?;
    if bytes.len() as u64 > limit {
        return Err(Error::TooLarge {
            path: path.to_owned(),
            limit_mib: LIMIT_MIB,
        });
    }
    if bytes.starts_with(BOM) {
        bytes.drain(..BOM.len());
    }
    String::from_utf8(bytes).map_err(|_| Error::UnsupportedEncoding(path.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn reads_utf8_with_and_without_bom() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("中文 笔记.md");
        fs::write(&path, "榫卯").unwrap();
        assert_eq!(read_document(&path).unwrap(), "榫卯");
        fs::write(&path, [BOM, "榫卯".as_bytes()].concat()).unwrap();
        assert_eq!(read_document(&path).unwrap(), "榫卯");
    }

    #[test]
    fn rejects_other_encodings_without_touching_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gbk.md");
        let gbk = [0xE9, 0xBE, 0xC3, 0xAE];
        fs::write(&path, gbk).unwrap();
        assert!(matches!(
            read_document(&path),
            Err(Error::UnsupportedEncoding(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), gbk);
    }

    #[test]
    fn rejects_oversized_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("large.md");
        File::create(&path)
            .unwrap()
            .set_len(LIMIT_MIB * 1024 * 1024 + 1)
            .unwrap();
        assert!(matches!(read_document(&path), Err(Error::TooLarge { .. })));
    }

    #[cfg(windows)]
    #[test]
    fn reports_files_locked_by_other_programs() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("locked.md");
        fs::write(&path, "正文").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(matches!(read_document(&path), Err(Error::Read { .. })));
        drop(lock);
        assert_eq!(read_document(&path).unwrap(), "正文");
    }
}
