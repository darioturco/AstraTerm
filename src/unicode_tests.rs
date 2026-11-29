#[test]
fn graphemes_survive_byte_chunks_and_keep_cursor_columns() {
    for cluster in ["👨‍👩‍👧‍👦", "👩🏽‍💻", "🇦🇷", "❤️", "1️⃣"]
    {
        let mut parser = vt100::Parser::new(4, 30, 10);
        for byte in format!("{cluster}X").as_bytes() {
            parser.process(&[*byte]);
        }
        assert_eq!(parser.screen().cell(0, 0).unwrap().contents(), cluster);
        assert!(parser.screen().cell(0, 0).unwrap().is_wide());
        assert!(parser.screen().cell(0, 1).unwrap().is_wide_continuation());
        assert_eq!(parser.screen().cell(0, 2).unwrap().contents(), "X");
        assert_eq!(parser.screen().cursor_position(), (0, 3));
        assert_eq!(parser.screen().contents(), format!("{cluster}X"));
    }
}

#[test]
fn variation_selector_expansion_wraps_the_whole_grapheme() {
    let mut parser = vt100::Parser::new(3, 4, 10);
    parser.process("abc❤️X".as_bytes());
    assert_eq!(parser.screen().cell(1, 0).unwrap().contents(), "❤️");
    assert_eq!(parser.screen().cell(1, 2).unwrap().contents(), "X");
    assert_eq!(parser.screen().cursor_position(), (1, 3));
}

#[test]
fn unicode_copy_keeps_accents_japanese_and_complete_emoji() {
    let mut parser = vt100::Parser::new(3, 60, 10);
    let text = "á ñ e\u{301} 日本語 👨‍👩‍👧‍👦";
    parser.process(text.as_bytes());
    assert_eq!(parser.screen().contents(), text);
    parser.process(b"\r\x1b[2Kok");
    assert_eq!(parser.screen().contents(), "ok");
}
