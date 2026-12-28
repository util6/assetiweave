use super::*;
use std::io::Write;

fn valid_sha() -> String {
    "a".repeat(64)
}

#[test]
fn parse_manifest_accepts_valid_v1_payload() {
    let raw = serde_json::json!({
        "schema_version": 1,
        "version": "0.8.0",
        "tag": "v0.8.0",
        "published_at": "2026-12-29T00:00:00Z",
        "targets": {
            "aarch64-apple-darwin": {
                "url": "https://example.com/aiwc_v0.8.0_macos_aarch64.tar.gz",
                "sha256": valid_sha(),
                "format": "tar.gz"
            }
        }
    })
    .to_string();
    let parsed = parse_manifest(&raw).expect("valid manifest");
    assert_eq!(parsed.schema_version, 1);
    assert_eq!(parsed.version, "0.8.0");
    assert_eq!(parsed.tag, "v0.8.0");
    assert!(validate_artifact(&parsed.targets["aarch64-apple-darwin"]).is_ok());
}

#[test]
fn validate_manifest_rejects_bad_schema_and_artifact() {
    let bad_schema = serde_json::json!({
        "schema_version": 2,
        "version": "0.8.0",
        "tag": "v0.8.0",
        "targets": {}
    })
    .to_string();
    assert!(parse_manifest(&bad_schema).is_err());

    assert!(validate_artifact(&CliTargetArtifact {
        url: "https://example.com/a.tar.gz".into(),
        sha256: "short".into(),
        format: "tar.gz".into(),
    })
    .is_err());

    assert!(validate_artifact(&CliTargetArtifact {
        url: "https://example.com/a.tar.xz".into(),
        sha256: valid_sha(),
        format: "tar.xz".into(),
    })
    .is_err());
}

#[test]
fn safe_archive_path_rejects_traversal_and_absolute_paths() {
    assert_eq!(normalize_safe_archive_path("aiwc").unwrap(), "aiwc");
    assert_eq!(normalize_safe_archive_path("./aiwc").unwrap(), "aiwc");
    assert!(normalize_safe_archive_path("../evil").is_err());
    assert!(normalize_safe_archive_path("/etc/passwd").is_err());
    assert!(normalize_safe_archive_path("sub/../../evil").is_err());
    assert!(normalize_safe_archive_path("a\\b").is_err());
}

#[test]
fn desktop_managed_guard_checks_existing_app_path() {
    let dir = tempfile::tempdir().unwrap();
    let existing_app = dir.path().join("AssetIWeave.app");
    fs::write(&existing_app, b"app").unwrap();

    let active_meta = CliInstallMetadata {
        schema_version: 1,
        managed_by: CliManagedBy::Desktop,
        installed_version: "0.7.0".into(),
        installed_sha256: valid_sha(),
        install_path: "/usr/local/bin/aiwc".into(),
        desktop_app_path: Some(existing_app.to_string_lossy().to_string()),
        path_auto_configured_once: true,
        updated_at: "2026-12-29T00:00:00Z".into(),
    };
    assert!(is_desktop_managed_active(Some(&active_meta)));

    let uninstalled_meta = CliInstallMetadata {
        desktop_app_path: Some(dir.path().join("missing.app").to_string_lossy().to_string()),
        ..active_meta
    };
    assert!(!is_desktop_managed_active(Some(&uninstalled_meta)));
}

fn build_zip_file(entries: &[(&str, &[u8], Option<u32>)]) -> NamedTempFile {
    let temp = NamedTempFile::new().unwrap();
    let mut writer = zip::ZipWriter::new(temp.reopen().unwrap());
    for (name, body, mode) in entries {
        let mut opts = zip::write::SimpleFileOptions::default();
        if let Some(m) = mode {
            opts = opts.unix_permissions(*m);
        }
        if *mode == Some(0o120777) {
            writer
                .add_symlink(*name, String::from_utf8_lossy(body).as_ref(), opts)
                .unwrap();
            continue;
        }
        writer.start_file(*name, opts).unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap();
    temp
}

#[test]
fn extract_zip_accepts_valid_and_rejects_zip_slip_or_symlink() {
    let dest = tempfile::tempdir().unwrap();
    let ok_zip = build_zip_file(&[("aiwc.exe", b"hello-aiwc", Some(0o100755))]);
    let (staged, sha) = extract_zip_binary(ok_zip.path(), dest.path(), "aiwc.exe").unwrap();
    assert_eq!(fs::read(staged.path()).unwrap(), b"hello-aiwc");
    assert_eq!(sha.len(), 64);

    let slip_zip = build_zip_file(&[
        ("aiwc.exe", b"ok", Some(0o100755)),
        ("../evil", b"bad", Some(0o100644)),
    ]);
    assert!(extract_zip_binary(slip_zip.path(), dest.path(), "aiwc.exe").is_err());

    let symlink_zip = build_zip_file(&[("aiwc.exe", b"/etc/passwd", Some(0o120777))]);
    assert!(extract_zip_binary(symlink_zip.path(), dest.path(), "aiwc.exe").is_err());
}

#[cfg(not(windows))]
#[test]
fn extract_tar_gz_accepts_valid_and_rejects_tar_slip_or_symlink() {
    use flate2::write::GzEncoder;
    use flate2::Compression;

    let make_tar_gz = |build: &dyn Fn(&mut tar::Builder<GzEncoder<File>>)| {
        let temp = NamedTempFile::new().unwrap();
        let enc = GzEncoder::new(temp.reopen().unwrap(), Compression::fast());
        let mut builder = tar::Builder::new(enc);
        build(&mut builder);
        let enc = builder.into_inner().unwrap();
        enc.finish().unwrap();
        temp
    };

    let dest = tempfile::tempdir().unwrap();
    let ok_tar = make_tar_gz(&|b| {
        let data = b"new-aiwc-binary";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        b.append_data(&mut header, "./aiwc", &data[..]).unwrap();
    });
    let (staged, sha) = extract_tar_gz_binary(ok_tar.path(), dest.path(), "aiwc").unwrap();
    assert_eq!(fs::read(staged.path()).unwrap(), b"new-aiwc-binary");
    assert_eq!(sha.len(), 64);

    let slip_tar = make_tar_gz(&|b| {
        let data = b"evil";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        // Bypass builder path sanitization to craft a real Tar Slip payload.
        b.append_data(&mut header, "aiwc", &data[..]).unwrap();
        let mut bad_header = tar::Header::new_gnu();
        bad_header.set_size(data.len() as u64);
        bad_header.set_mode(0o644);
        let path_bytes = b"../evil";
        bad_header.as_gnu_mut().unwrap().name[..path_bytes.len()].copy_from_slice(path_bytes);
        bad_header.set_cksum();
        b.append(&bad_header, &data[..]).unwrap();
    });
    assert!(extract_tar_gz_binary(slip_tar.path(), dest.path(), "aiwc").is_err());

    let symlink_tar = make_tar_gz(&|b| {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_cksum();
        b.append_link(&mut header, "aiwc", "/bin/sh").unwrap();
    });
    assert!(extract_tar_gz_binary(symlink_tar.path(), dest.path(), "aiwc").is_err());
}

#[test]
fn loopback_detection_disables_proxy_only_for_local_hosts() {
    assert!(is_loopback_url("http://127.0.0.1:8080/cli-manifest.json"));
    assert!(is_loopback_url("http://localhost:8080/cli-manifest.json"));
    assert!(is_loopback_url("http://[::1]:8080/cli-manifest.json"));
    assert!(!is_loopback_url(
        "https://github.com/util6/assetiweave-releases/releases/latest/download/cli-manifest.json"
    ));
}
