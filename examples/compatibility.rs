//! Visual fixture: cargo build --release --example compatibility, then launch
//! target/release/examples/compatibility[.exe] from AstraTerm's launcher.
use std::io::{self, Write};
fn main() -> io::Result<()> {
    let mut out = io::stdout();
    writeln!(out, "\x1b[2J\x1b[HAstraTerm compatibility fixture")?;
    for i in 0..16 {
        write!(out, "\x1b[48;5;{i}m  {i:02}  ")?;
    }
    writeln!(
        out,
        "\x1b[0m\r\n\x1b[1mBold\x1b[0m / \x1b[3mitalic\x1b[0m / \x1b[4munderline\x1b[0m / \x1b[7minverse\x1b[0m"
    )?;
    writeln!(out, "\x1b[38;2;100;200;250mRGB color\x1b[0m")?;
    writeln!(out, "CJK:       |A界B| 日本語")?;
    writeln!(
        out,
        "\x1b[38;2;217;119;87m ▐▛███▜▌\r\n▝▜█████▛▘\r\n  ▘▘ ▝▝\x1b[0m"
    )?;
    writeln!(out, "Blocks: ▀▁▂▃▄▅▆▇█▉▊▋▌▍▎▏▐░▒▓▔▕▖▗▘▙▚▛▜▝▞▟")?;
    writeln!(out, "Combining: |Ae\u{301}B|")?;
    writeln!(out, "Emoji:     |A🙂B|")?;
    writeln!(
        out,
        "ZWJ probe: |A👩‍💻B| (width depends on terminal grapheme support)"
    )?;
    for i in 0..10 {
        write!(out, "\r\x1b[2KRedraw {i}/9: should remain on one line")?;
        out.flush()?;
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    writeln!(
        out,
        "\r\n\x1b[?1049hTemporary alternate screen\x1b[?1049lBack on original screen"
    )?;
    writeln!(
        out,
        "\x1b[?2026hSynchronized update\x1b[?2026l\r\nFixture complete"
    )?;
    out.flush()
}
