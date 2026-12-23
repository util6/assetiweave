use super::*;

#[test]
fn decodes_base64_image_data_urls() {
    let image = decode_prompt_clipboard_image(&PromptClipboardImageAttachment {
        name: "diagram.png".to_string(),
        mime_type: "image/png".to_string(),
        data_url: "data:image/png;base64,aGVsbG8=".to_string(),
    })
    .expect("decode image");

    assert_eq!(image.mime_type, "image/png");
    assert_eq!(image.bytes, b"hello");
}

#[test]
fn rejects_non_image_data_urls() {
    let error = decode_prompt_clipboard_image(&PromptClipboardImageAttachment {
        name: "note.txt".to_string(),
        mime_type: "text/plain".to_string(),
        data_url: "data:text/plain;base64,aGVsbG8=".to_string(),
    })
    .expect_err("reject non-image");

    assert!(error.to_string().contains("image"));
}

#[test]
fn creates_safe_prompt_clipboard_file_names() {
    assert_eq!(
        prompt_clipboard_image_file_name(0, "../screen shot.png", "image/png"),
        "01-screen-shot.png"
    );
    assert_eq!(
        prompt_clipboard_image_file_name(1, "diagram", "image/jpeg"),
        "02-diagram.jpg"
    );
}

#[test]
fn standard_base64_decoder_covers_padding_and_rejects_malformed_input() {
    assert_eq!(decode_standard_base64(""), Ok(vec![]));
    assert_eq!(decode_standard_base64("Zg=="), Ok(b"f".to_vec()));
    assert_eq!(decode_standard_base64("Zm8="), Ok(b"fo".to_vec()));
    assert_eq!(decode_standard_base64("Zm9v"), Ok(b"foo".to_vec()));
    assert_eq!(decode_standard_base64("Zm9vYmFy"), Ok(b"foobar".to_vec()));
    assert_eq!(decode_standard_base64("+/8="), Ok(vec![0xfb, 0xff]));

    assert!(decode_standard_base64("abc").is_err());
    assert!(decode_standard_base64("ab=c").is_err());
    assert!(decode_standard_base64("a=== ").is_err());
    assert!(decode_standard_base64("ab==abcd").is_err());
    assert!(decode_standard_base64("Zh==").is_err()); // non-zero trailing bits
    assert!(decode_standard_base64("Zm9=").is_err()); // non-zero trailing bits
    assert!(decode_standard_base64("ab*d").is_err());
    assert!(decode_standard_base64("Zm9v\n").is_err());
}
