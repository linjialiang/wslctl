//! Accept only the pinned Microsoft bundle. Never use an archive path on disk.
//! Keep both levels bounded and verify the extracted MSI again before execution.
use crate::{Result, runtime::DIGEST};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, Write};

fn stream(
    mut input: impl Read,
    mut output: impl Write,
    limit: u64,
    check: &impl Fn() -> Result<()>,
) -> Result<(u64, String)> {
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        check()?;
        let n = input.read(&mut buffer).map_err(|_| DIGEST)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > limit {
            return Err(DIGEST);
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(|_| {
            crate::Failure::new(
                "runtime",
                "windows.msi-path",
                "无法写入离线安装文件，请检查临时目录和磁盘空间。",
            )
        })?;
    }
    Ok((bytes, format!("{:x}", hash.finalize())))
}

fn entry<R: Read + Seek>(
    mut source: R,
    name: &str,
    output: impl Write,
    limit: u64,
    check: &impl Fn() -> Result<()>,
) -> Result<(u64, String)> {
    source.rewind().map_err(|_| DIGEST)?;
    let mut zip = zip::ZipArchive::new(source).map_err(|_| DIGEST)?;
    let file = zip.by_name(name).map_err(|_| DIGEST)?;
    if !file.is_file() || file.is_symlink() || file.size() > limit {
        return Err(DIGEST);
    }
    let expected = file.size();
    let result = stream(file, output, limit, check)?;
    if result.0 != expected {
        return Err(DIGEST);
    }
    Ok(result)
}

pub(crate) fn extract(
    mut source: impl Read + Seek,
    output: impl Write,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    let pins = wslctl_download::runtime_pins();
    let bundle = &pins.assets[2];
    if stream(&mut source, std::io::sink(), bundle.size, &check)?
        != (bundle.size, bundle.sha256.clone())
    {
        return Err(DIGEST);
    }
    let mut inner = tempfile::tempfile().map_err(|_| DIGEST)?;
    entry(
        source,
        &format!("Microsoft.WSL_{}.0_x64.msix", pins.version),
        &mut inner,
        bundle.size,
        &check,
    )?;
    let msi = &pins.assets[0];
    if entry(inner, "wsl.msi", output, msi.size, &check)? != (msi.size, msi.sha256.clone()) {
        return Err(DIGEST);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn compressed_entry_only_uses_exact_name_and_respects_limit() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "wsl.msi",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(b"test").unwrap();
        let mut source = zip.finish().unwrap();
        let mut result = Vec::new();
        entry(&mut source, "wsl.msi", &mut result, 4, &|| Ok(())).unwrap();
        assert_eq!(result, b"test");
        assert!(entry(&mut source, "other.msi", Vec::new(), 10, &|| Ok(())).is_err());
        assert!(entry(&mut source, "wsl.msi", Vec::new(), 2, &|| Ok(())).is_err());
        source.rewind().unwrap();
        assert!(extract(source, Vec::new(), || Ok(())).is_err());
    }

    #[test]
    fn verify_official_bundle_when_supplied() {
        if let Some(path) = std::env::var_os("WSLCTL_TEST_MSIX") {
            extract(std::fs::File::open(path).unwrap(), std::io::sink(), || {
                Ok(())
            })
            .unwrap();
        }
    }
}
