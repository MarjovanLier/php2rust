//! Laravel 13's `email` rule without parameters: its length and line-break checks, then
//! egulias/email-validator 4.0.5's `RFCValidation`, ported from its lexer and parsers
//! (P2R-906). Only the verdict counts, so the warnings are left out.

const S_EMPTY: i32 = -1;
const C_NUL: i32 = 0;
const S_HTAB: i32 = 9;
const S_LF: i32 = 10;
const S_CR: i32 = 13;
const S_SP: i32 = 32;
const S_DQUOTE: i32 = 34;
const S_OPENPARENTHESIS: i32 = 40;
const S_CLOSEPARENTHESIS: i32 = 41;
const S_COMMA: i32 = 44;
const S_HYPHEN: i32 = 45;
const S_DOT: i32 = 46;
const S_SLASH: i32 = 47;
const S_COLON: i32 = 58;
const S_SEMICOLON: i32 = 59;
const S_LOWERTHAN: i32 = 60;
const S_GREATERTHAN: i32 = 62;
const S_AT: i32 = 64;
const S_OPENBRACKET: i32 = 91;
const S_BACKSLASH: i32 = 92;
const S_CLOSEBRACKET: i32 = 93;
const GENERIC: i32 = 300;
const INVALID: i32 = 302;
const CRLF: i32 = 1310;

/// `EmailLexer::$charValue`: the type of a token that is one of its keys.
fn char_value(value: &str) -> Option<i32> {
    Some(match value {
        "{" => 123,
        "}" => 125,
        "(" => S_OPENPARENTHESIS,
        ")" => S_CLOSEPARENTHESIS,
        "<" => S_LOWERTHAN,
        ">" => S_GREATERTHAN,
        "[" => S_OPENBRACKET,
        "]" => S_CLOSEBRACKET,
        ":" => S_COLON,
        ";" => S_SEMICOLON,
        "@" => S_AT,
        "\\" => S_BACKSLASH,
        "/" => S_SLASH,
        "," => S_COMMA,
        "." => S_DOT,
        "'" => 39,
        "`" => 96,
        "\"" => S_DQUOTE,
        "-" => S_HYPHEN,
        "::" => 5858,
        " " => S_SP,
        "\t" => S_HTAB,
        "\r" => S_CR,
        "\n" => S_LF,
        "\r\n" => CRLF,
        "IPv6" => 301,
        "*" => 42,
        "!" => 33,
        "&" => 38,
        "^" => 94,
        "$" => 36,
        "%" => 37,
        "~" => 126,
        "|" => 124,
        "_" => 95,
        "=" => 61,
        "+" => 43,
        "\u{bf}" => 168,
        "?" => 63,
        "#" => 35,
        "\u{a1}" => 173,
        _ => return None,
    })
}

/// `EmailLexer::getType`: a key of `$charValue`, NUL, a token of symbols and control or
/// unassigned characters only (`INVALID`), or any other token (`GENERIC`).
fn token_type(value: &str) -> i32 {
    if let Some(kind) = char_value(value) {
        return kind;
    }
    if value == "\0" {
        return C_NUL;
    }
    if value.chars().any(plain) {
        GENERIC
    } else {
        INVALID
    }
}

/// A character that `/[^\p{S}\p{C}\p{Cc}]+/iu` matches: an ASCII letter, digit, space or
/// punctuation, or a character in `PLAIN`.
fn plain(c: char) -> bool {
    let code = u32::from(c);
    if code < 0x80 {
        return (0x20..0x7f).contains(&code)
            && !matches!(c, '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~');
    }
    PLAIN
        .binary_search_by(|&(from, to)| {
            if to < code {
                std::cmp::Ordering::Less
            } else if from > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The ranges above U+007F of the characters that are neither a symbol nor an other in
/// PCRE2 10.49 (Unicode 17), as measured from PHP 8.3 to 8.6; a Unicode table of a
/// Rust crate gives another Unicode version (P2R-906). Public for the test that measures
/// it again from PHP.
#[rustfmt::skip]
pub const PLAIN: &[(u32, u32)] = &[
    (0xA0, 0xA1), (0xA7, 0xA7), (0xAA, 0xAB), (0xB2, 0xB3), (0xB5, 0xB7),
    (0xB9, 0xD6), (0xD8, 0xF6), (0xF8, 0x2C1), (0x2C6, 0x2D1), (0x2E0, 0x2E4),
    (0x2EC, 0x2EC), (0x2EE, 0x2EE), (0x300, 0x374), (0x376, 0x377), (0x37A, 0x37F),
    (0x386, 0x38A), (0x38C, 0x38C), (0x38E, 0x3A1), (0x3A3, 0x3F5), (0x3F7, 0x481),
    (0x483, 0x52F), (0x531, 0x556), (0x559, 0x58A), (0x591, 0x5C7), (0x5D0, 0x5EA),
    (0x5EF, 0x5F4), (0x609, 0x60A), (0x60C, 0x60D), (0x610, 0x61B), (0x61D, 0x6DC),
    (0x6DF, 0x6E8), (0x6EA, 0x6FC), (0x6FF, 0x70D), (0x710, 0x74A), (0x74D, 0x7B1),
    (0x7C0, 0x7F5), (0x7F7, 0x7FA), (0x7FD, 0x7FD), (0x800, 0x82D), (0x830, 0x83E),
    (0x840, 0x85B), (0x85E, 0x85E), (0x860, 0x86A), (0x870, 0x887), (0x889, 0x88F),
    (0x897, 0x8E1), (0x8E3, 0x983), (0x985, 0x98C), (0x98F, 0x990), (0x993, 0x9A8),
    (0x9AA, 0x9B0), (0x9B2, 0x9B2), (0x9B6, 0x9B9), (0x9BC, 0x9C4), (0x9C7, 0x9C8),
    (0x9CB, 0x9CE), (0x9D7, 0x9D7), (0x9DC, 0x9DD), (0x9DF, 0x9E3), (0x9E6, 0x9F1),
    (0x9F4, 0x9F9), (0x9FC, 0x9FE), (0xA01, 0xA03), (0xA05, 0xA0A), (0xA0F, 0xA10),
    (0xA13, 0xA28), (0xA2A, 0xA30), (0xA32, 0xA33), (0xA35, 0xA36), (0xA38, 0xA39),
    (0xA3C, 0xA3C), (0xA3E, 0xA42), (0xA47, 0xA48), (0xA4B, 0xA4D), (0xA51, 0xA51),
    (0xA59, 0xA5C), (0xA5E, 0xA5E), (0xA66, 0xA76), (0xA81, 0xA83), (0xA85, 0xA8D),
    (0xA8F, 0xA91), (0xA93, 0xAA8), (0xAAA, 0xAB0), (0xAB2, 0xAB3), (0xAB5, 0xAB9),
    (0xABC, 0xAC5), (0xAC7, 0xAC9), (0xACB, 0xACD), (0xAD0, 0xAD0), (0xAE0, 0xAE3),
    (0xAE6, 0xAF0), (0xAF9, 0xAFF), (0xB01, 0xB03), (0xB05, 0xB0C), (0xB0F, 0xB10),
    (0xB13, 0xB28), (0xB2A, 0xB30), (0xB32, 0xB33), (0xB35, 0xB39), (0xB3C, 0xB44),
    (0xB47, 0xB48), (0xB4B, 0xB4D), (0xB55, 0xB57), (0xB5C, 0xB5D), (0xB5F, 0xB63),
    (0xB66, 0xB6F), (0xB71, 0xB77), (0xB82, 0xB83), (0xB85, 0xB8A), (0xB8E, 0xB90),
    (0xB92, 0xB95), (0xB99, 0xB9A), (0xB9C, 0xB9C), (0xB9E, 0xB9F), (0xBA3, 0xBA4),
    (0xBA8, 0xBAA), (0xBAE, 0xBB9), (0xBBE, 0xBC2), (0xBC6, 0xBC8), (0xBCA, 0xBCD),
    (0xBD0, 0xBD0), (0xBD7, 0xBD7), (0xBE6, 0xBF2), (0xC00, 0xC0C), (0xC0E, 0xC10),
    (0xC12, 0xC28), (0xC2A, 0xC39), (0xC3C, 0xC44), (0xC46, 0xC48), (0xC4A, 0xC4D),
    (0xC55, 0xC56), (0xC58, 0xC5A), (0xC5C, 0xC5D), (0xC60, 0xC63), (0xC66, 0xC6F),
    (0xC77, 0xC7E), (0xC80, 0xC8C), (0xC8E, 0xC90), (0xC92, 0xCA8), (0xCAA, 0xCB3),
    (0xCB5, 0xCB9), (0xCBC, 0xCC4), (0xCC6, 0xCC8), (0xCCA, 0xCCD), (0xCD5, 0xCD6),
    (0xCDC, 0xCDE), (0xCE0, 0xCE3), (0xCE6, 0xCEF), (0xCF1, 0xCF3), (0xD00, 0xD0C),
    (0xD0E, 0xD10), (0xD12, 0xD44), (0xD46, 0xD48), (0xD4A, 0xD4E), (0xD54, 0xD63),
    (0xD66, 0xD78), (0xD7A, 0xD7F), (0xD81, 0xD83), (0xD85, 0xD96), (0xD9A, 0xDB1),
    (0xDB3, 0xDBB), (0xDBD, 0xDBD), (0xDC0, 0xDC6), (0xDCA, 0xDCA), (0xDCF, 0xDD4),
    (0xDD6, 0xDD6), (0xDD8, 0xDDF), (0xDE6, 0xDEF), (0xDF2, 0xDF4), (0xE01, 0xE3A),
    (0xE40, 0xE5B), (0xE81, 0xE82), (0xE84, 0xE84), (0xE86, 0xE8A), (0xE8C, 0xEA3),
    (0xEA5, 0xEA5), (0xEA7, 0xEBD), (0xEC0, 0xEC4), (0xEC6, 0xEC6), (0xEC8, 0xECE),
    (0xED0, 0xED9), (0xEDC, 0xEDF), (0xF00, 0xF00), (0xF04, 0xF12), (0xF14, 0xF14),
    (0xF18, 0xF19), (0xF20, 0xF33), (0xF35, 0xF35), (0xF37, 0xF37), (0xF39, 0xF47),
    (0xF49, 0xF6C), (0xF71, 0xF97), (0xF99, 0xFBC), (0xFC6, 0xFC6), (0xFD0, 0xFD4),
    (0xFD9, 0xFDA), (0x1000, 0x109D), (0x10A0, 0x10C5), (0x10C7, 0x10C7), (0x10CD, 0x10CD),
    (0x10D0, 0x1248), (0x124A, 0x124D), (0x1250, 0x1256), (0x1258, 0x1258), (0x125A, 0x125D),
    (0x1260, 0x1288), (0x128A, 0x128D), (0x1290, 0x12B0), (0x12B2, 0x12B5), (0x12B8, 0x12BE),
    (0x12C0, 0x12C0), (0x12C2, 0x12C5), (0x12C8, 0x12D6), (0x12D8, 0x1310), (0x1312, 0x1315),
    (0x1318, 0x135A), (0x135D, 0x137C), (0x1380, 0x138F), (0x13A0, 0x13F5), (0x13F8, 0x13FD),
    (0x1400, 0x166C), (0x166E, 0x169C), (0x16A0, 0x16F8), (0x1700, 0x1715), (0x171F, 0x1736),
    (0x1740, 0x1753), (0x1760, 0x176C), (0x176E, 0x1770), (0x1772, 0x1773), (0x1780, 0x17DA),
    (0x17DC, 0x17DD), (0x17E0, 0x17E9), (0x17F0, 0x17F9), (0x1800, 0x180D), (0x180F, 0x1819),
    (0x1820, 0x1878), (0x1880, 0x18AA), (0x18B0, 0x18F5), (0x1900, 0x191E), (0x1920, 0x192B),
    (0x1930, 0x193B), (0x1944, 0x196D), (0x1970, 0x1974), (0x1980, 0x19AB), (0x19B0, 0x19C9),
    (0x19D0, 0x19DA), (0x1A00, 0x1A1B), (0x1A1E, 0x1A5E), (0x1A60, 0x1A7C), (0x1A7F, 0x1A89),
    (0x1A90, 0x1A99), (0x1AA0, 0x1AAD), (0x1AB0, 0x1ADD), (0x1AE0, 0x1AEB), (0x1B00, 0x1B4C),
    (0x1B4E, 0x1B60), (0x1B6B, 0x1B73), (0x1B7D, 0x1BF3), (0x1BFC, 0x1C37), (0x1C3B, 0x1C49),
    (0x1C4D, 0x1C8A), (0x1C90, 0x1CBA), (0x1CBD, 0x1CC7), (0x1CD0, 0x1CFA), (0x1D00, 0x1F15),
    (0x1F18, 0x1F1D), (0x1F20, 0x1F45), (0x1F48, 0x1F4D), (0x1F50, 0x1F57), (0x1F59, 0x1F59),
    (0x1F5B, 0x1F5B), (0x1F5D, 0x1F5D), (0x1F5F, 0x1F7D), (0x1F80, 0x1FB4), (0x1FB6, 0x1FBC),
    (0x1FBE, 0x1FBE), (0x1FC2, 0x1FC4), (0x1FC6, 0x1FCC), (0x1FD0, 0x1FD3), (0x1FD6, 0x1FDB),
    (0x1FE0, 0x1FEC), (0x1FF2, 0x1FF4), (0x1FF6, 0x1FFC), (0x2000, 0x200A), (0x2010, 0x2029),
    (0x202F, 0x2043), (0x2045, 0x2051), (0x2053, 0x205F), (0x2070, 0x2071), (0x2074, 0x2079),
    (0x207D, 0x2089), (0x208D, 0x208E), (0x2090, 0x209C), (0x20D0, 0x20F0), (0x2102, 0x2102),
    (0x2107, 0x2107), (0x210A, 0x2113), (0x2115, 0x2115), (0x2119, 0x211D), (0x2124, 0x2124),
    (0x2126, 0x2126), (0x2128, 0x2128), (0x212A, 0x212D), (0x212F, 0x2139), (0x213C, 0x213F),
    (0x2145, 0x2149), (0x214E, 0x214E), (0x2150, 0x2189), (0x2308, 0x230B), (0x2329, 0x232A),
    (0x2460, 0x249B), (0x24EA, 0x24FF), (0x2768, 0x2793), (0x27C5, 0x27C6), (0x27E6, 0x27EF),
    (0x2983, 0x2998), (0x29D8, 0x29DB), (0x29FC, 0x29FD), (0x2C00, 0x2CE4), (0x2CEB, 0x2CF3),
    (0x2CF9, 0x2D25), (0x2D27, 0x2D27), (0x2D2D, 0x2D2D), (0x2D30, 0x2D67), (0x2D6F, 0x2D70),
    (0x2D7F, 0x2D96), (0x2DA0, 0x2DA6), (0x2DA8, 0x2DAE), (0x2DB0, 0x2DB6), (0x2DB8, 0x2DBE),
    (0x2DC0, 0x2DC6), (0x2DC8, 0x2DCE), (0x2DD0, 0x2DD6), (0x2DD8, 0x2DDE), (0x2DE0, 0x2E4F),
    (0x2E52, 0x2E5D), (0x3000, 0x3003), (0x3005, 0x3011), (0x3014, 0x301F), (0x3021, 0x3035),
    (0x3038, 0x303D), (0x3041, 0x3096), (0x3099, 0x309A), (0x309D, 0x30FF), (0x3105, 0x312F),
    (0x3131, 0x318E), (0x3192, 0x3195), (0x31A0, 0x31BF), (0x31F0, 0x31FF), (0x3220, 0x3229),
    (0x3248, 0x324F), (0x3251, 0x325F), (0x3280, 0x3289), (0x32B1, 0x32BF), (0x3400, 0x4DBF),
    (0x4E00, 0xA48C), (0xA4D0, 0xA62B), (0xA640, 0xA6F7), (0xA717, 0xA71F), (0xA722, 0xA788),
    (0xA78B, 0xA7DC), (0xA7F1, 0xA827), (0xA82C, 0xA82C), (0xA830, 0xA835), (0xA840, 0xA877),
    (0xA880, 0xA8C5), (0xA8CE, 0xA8D9), (0xA8E0, 0xA953), (0xA95F, 0xA97C), (0xA980, 0xA9CD),
    (0xA9CF, 0xA9D9), (0xA9DE, 0xA9FE), (0xAA00, 0xAA36), (0xAA40, 0xAA4D), (0xAA50, 0xAA59),
    (0xAA5C, 0xAA76), (0xAA7A, 0xAAC2), (0xAADB, 0xAAF6), (0xAB01, 0xAB06), (0xAB09, 0xAB0E),
    (0xAB11, 0xAB16), (0xAB20, 0xAB26), (0xAB28, 0xAB2E), (0xAB30, 0xAB5A), (0xAB5C, 0xAB69),
    (0xAB70, 0xABED), (0xABF0, 0xABF9), (0xAC00, 0xD7A3), (0xD7B0, 0xD7C6), (0xD7CB, 0xD7FB),
    (0xF900, 0xFA6D), (0xFA70, 0xFAD9), (0xFB00, 0xFB06), (0xFB13, 0xFB17), (0xFB1D, 0xFB28),
    (0xFB2A, 0xFB36), (0xFB38, 0xFB3C), (0xFB3E, 0xFB3E), (0xFB40, 0xFB41), (0xFB43, 0xFB44),
    (0xFB46, 0xFBB1), (0xFBD3, 0xFD3F), (0xFD50, 0xFD8F), (0xFD92, 0xFDC7), (0xFDF0, 0xFDFB),
    (0xFE00, 0xFE19), (0xFE20, 0xFE52), (0xFE54, 0xFE61), (0xFE63, 0xFE63), (0xFE68, 0xFE68),
    (0xFE6A, 0xFE6B), (0xFE70, 0xFE74), (0xFE76, 0xFEFC), (0xFF01, 0xFF03), (0xFF05, 0xFF0A),
    (0xFF0C, 0xFF1B), (0xFF1F, 0xFF3D), (0xFF3F, 0xFF3F), (0xFF41, 0xFF5B), (0xFF5D, 0xFF5D),
    (0xFF5F, 0xFFBE), (0xFFC2, 0xFFC7), (0xFFCA, 0xFFCF), (0xFFD2, 0xFFD7), (0xFFDA, 0xFFDC),
    (0x10000, 0x1000B), (0x1000D, 0x10026), (0x10028, 0x1003A), (0x1003C, 0x1003D), (0x1003F, 0x1004D),
    (0x10050, 0x1005D), (0x10080, 0x100FA), (0x10100, 0x10102), (0x10107, 0x10133), (0x10140, 0x10178),
    (0x1018A, 0x1018B), (0x101FD, 0x101FD), (0x10280, 0x1029C), (0x102A0, 0x102D0), (0x102E0, 0x102FB),
    (0x10300, 0x10323), (0x1032D, 0x1034A), (0x10350, 0x1037A), (0x10380, 0x1039D), (0x1039F, 0x103C3),
    (0x103C8, 0x103D5), (0x10400, 0x1049D), (0x104A0, 0x104A9), (0x104B0, 0x104D3), (0x104D8, 0x104FB),
    (0x10500, 0x10527), (0x10530, 0x10563), (0x1056F, 0x1057A), (0x1057C, 0x1058A), (0x1058C, 0x10592),
    (0x10594, 0x10595), (0x10597, 0x105A1), (0x105A3, 0x105B1), (0x105B3, 0x105B9), (0x105BB, 0x105BC),
    (0x105C0, 0x105F3), (0x10600, 0x10736), (0x10740, 0x10755), (0x10760, 0x10767), (0x10780, 0x10785),
    (0x10787, 0x107B0), (0x107B2, 0x107BA), (0x10800, 0x10805), (0x10808, 0x10808), (0x1080A, 0x10835),
    (0x10837, 0x10838), (0x1083C, 0x1083C), (0x1083F, 0x10855), (0x10857, 0x10876), (0x10879, 0x1089E),
    (0x108A7, 0x108AF), (0x108E0, 0x108F2), (0x108F4, 0x108F5), (0x108FB, 0x1091B), (0x1091F, 0x10939),
    (0x1093F, 0x10959), (0x10980, 0x109B7), (0x109BC, 0x109CF), (0x109D2, 0x10A03), (0x10A05, 0x10A06),
    (0x10A0C, 0x10A13), (0x10A15, 0x10A17), (0x10A19, 0x10A35), (0x10A38, 0x10A3A), (0x10A3F, 0x10A48),
    (0x10A50, 0x10A58), (0x10A60, 0x10A9F), (0x10AC0, 0x10AC7), (0x10AC9, 0x10AE6), (0x10AEB, 0x10AF6),
    (0x10B00, 0x10B35), (0x10B39, 0x10B55), (0x10B58, 0x10B72), (0x10B78, 0x10B91), (0x10B99, 0x10B9C),
    (0x10BA9, 0x10BAF), (0x10C00, 0x10C48), (0x10C80, 0x10CB2), (0x10CC0, 0x10CF2), (0x10CFA, 0x10D27),
    (0x10D30, 0x10D39), (0x10D40, 0x10D65), (0x10D69, 0x10D85), (0x10E60, 0x10E7E), (0x10E80, 0x10EA9),
    (0x10EAB, 0x10EAD), (0x10EB0, 0x10EB1), (0x10EC2, 0x10EC7), (0x10ED0, 0x10ED0), (0x10EFA, 0x10F27),
    (0x10F30, 0x10F59), (0x10F70, 0x10F89), (0x10FB0, 0x10FCB), (0x10FE0, 0x10FF6), (0x11000, 0x1104D),
    (0x11052, 0x11075), (0x1107F, 0x110BC), (0x110BE, 0x110C2), (0x110D0, 0x110E8), (0x110F0, 0x110F9),
    (0x11100, 0x11134), (0x11136, 0x11147), (0x11150, 0x11176), (0x11180, 0x111DF), (0x111E1, 0x111F4),
    (0x11200, 0x11211), (0x11213, 0x11241), (0x11280, 0x11286), (0x11288, 0x11288), (0x1128A, 0x1128D),
    (0x1128F, 0x1129D), (0x1129F, 0x112A9), (0x112B0, 0x112EA), (0x112F0, 0x112F9), (0x11300, 0x11303),
    (0x11305, 0x1130C), (0x1130F, 0x11310), (0x11313, 0x11328), (0x1132A, 0x11330), (0x11332, 0x11333),
    (0x11335, 0x11339), (0x1133B, 0x11344), (0x11347, 0x11348), (0x1134B, 0x1134D), (0x11350, 0x11350),
    (0x11357, 0x11357), (0x1135D, 0x11363), (0x11366, 0x1136C), (0x11370, 0x11374), (0x11380, 0x11389),
    (0x1138B, 0x1138B), (0x1138E, 0x1138E), (0x11390, 0x113B5), (0x113B7, 0x113C0), (0x113C2, 0x113C2),
    (0x113C5, 0x113C5), (0x113C7, 0x113CA), (0x113CC, 0x113D5), (0x113D7, 0x113D8), (0x113E1, 0x113E2),
    (0x11400, 0x1145B), (0x1145D, 0x11461), (0x11480, 0x114C7), (0x114D0, 0x114D9), (0x11580, 0x115B5),
    (0x115B8, 0x115DD), (0x11600, 0x11644), (0x11650, 0x11659), (0x11660, 0x1166C), (0x11680, 0x116B9),
    (0x116C0, 0x116C9), (0x116D0, 0x116E3), (0x11700, 0x1171A), (0x1171D, 0x1172B), (0x11730, 0x1173E),
    (0x11740, 0x11746), (0x11800, 0x1183B), (0x118A0, 0x118F2), (0x118FF, 0x11906), (0x11909, 0x11909),
    (0x1190C, 0x11913), (0x11915, 0x11916), (0x11918, 0x11935), (0x11937, 0x11938), (0x1193B, 0x11946),
    (0x11950, 0x11959), (0x119A0, 0x119A7), (0x119AA, 0x119D7), (0x119DA, 0x119E4), (0x11A00, 0x11A47),
    (0x11A50, 0x11AA2), (0x11AB0, 0x11AF8), (0x11B00, 0x11B09), (0x11B60, 0x11B67), (0x11BC0, 0x11BE1),
    (0x11BF0, 0x11BF9), (0x11C00, 0x11C08), (0x11C0A, 0x11C36), (0x11C38, 0x11C45), (0x11C50, 0x11C6C),
    (0x11C70, 0x11C8F), (0x11C92, 0x11CA7), (0x11CA9, 0x11CB6), (0x11D00, 0x11D06), (0x11D08, 0x11D09),
    (0x11D0B, 0x11D36), (0x11D3A, 0x11D3A), (0x11D3C, 0x11D3D), (0x11D3F, 0x11D47), (0x11D50, 0x11D59),
    (0x11D60, 0x11D65), (0x11D67, 0x11D68), (0x11D6A, 0x11D8E), (0x11D90, 0x11D91), (0x11D93, 0x11D98),
    (0x11DA0, 0x11DA9), (0x11DB0, 0x11DDB), (0x11DE0, 0x11DE9), (0x11EE0, 0x11EF8), (0x11F00, 0x11F10),
    (0x11F12, 0x11F3A), (0x11F3E, 0x11F5A), (0x11FB0, 0x11FB0), (0x11FC0, 0x11FD4), (0x11FFF, 0x12399),
    (0x12400, 0x1246E), (0x12470, 0x12474), (0x12480, 0x12543), (0x12F90, 0x12FF2), (0x13000, 0x1342F),
    (0x13440, 0x13455), (0x13460, 0x143FA), (0x14400, 0x14646), (0x16100, 0x16139), (0x16800, 0x16A38),
    (0x16A40, 0x16A5E), (0x16A60, 0x16A69), (0x16A6E, 0x16ABE), (0x16AC0, 0x16AC9), (0x16AD0, 0x16AED),
    (0x16AF0, 0x16AF5), (0x16B00, 0x16B3B), (0x16B40, 0x16B44), (0x16B50, 0x16B59), (0x16B5B, 0x16B61),
    (0x16B63, 0x16B77), (0x16B7D, 0x16B8F), (0x16D40, 0x16D79), (0x16E40, 0x16E9A), (0x16EA0, 0x16EB8),
    (0x16EBB, 0x16ED3), (0x16F00, 0x16F4A), (0x16F4F, 0x16F87), (0x16F8F, 0x16F9F), (0x16FE0, 0x16FE4),
    (0x16FF0, 0x16FF6), (0x17000, 0x18CD5), (0x18CFF, 0x18D1E), (0x18D80, 0x18DF2), (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB), (0x1AFFD, 0x1AFFE), (0x1B000, 0x1B122), (0x1B132, 0x1B132), (0x1B150, 0x1B152),
    (0x1B155, 0x1B155), (0x1B164, 0x1B167), (0x1B170, 0x1B2FB), (0x1BC00, 0x1BC6A), (0x1BC70, 0x1BC7C),
    (0x1BC80, 0x1BC88), (0x1BC90, 0x1BC99), (0x1BC9D, 0x1BC9F), (0x1CCF0, 0x1CCF9), (0x1CF00, 0x1CF2D),
    (0x1CF30, 0x1CF46), (0x1D165, 0x1D169), (0x1D16D, 0x1D172), (0x1D17B, 0x1D182), (0x1D185, 0x1D18B),
    (0x1D1AA, 0x1D1AD), (0x1D242, 0x1D244), (0x1D2C0, 0x1D2D3), (0x1D2E0, 0x1D2F3), (0x1D360, 0x1D378),
    (0x1D400, 0x1D454), (0x1D456, 0x1D49C), (0x1D49E, 0x1D49F), (0x1D4A2, 0x1D4A2), (0x1D4A5, 0x1D4A6),
    (0x1D4A9, 0x1D4AC), (0x1D4AE, 0x1D4B9), (0x1D4BB, 0x1D4BB), (0x1D4BD, 0x1D4C3), (0x1D4C5, 0x1D505),
    (0x1D507, 0x1D50A), (0x1D50D, 0x1D514), (0x1D516, 0x1D51C), (0x1D51E, 0x1D539), (0x1D53B, 0x1D53E),
    (0x1D540, 0x1D544), (0x1D546, 0x1D546), (0x1D54A, 0x1D550), (0x1D552, 0x1D6A5), (0x1D6A8, 0x1D6C0),
    (0x1D6C2, 0x1D6DA), (0x1D6DC, 0x1D6FA), (0x1D6FC, 0x1D714), (0x1D716, 0x1D734), (0x1D736, 0x1D74E),
    (0x1D750, 0x1D76E), (0x1D770, 0x1D788), (0x1D78A, 0x1D7A8), (0x1D7AA, 0x1D7C2), (0x1D7C4, 0x1D7CB),
    (0x1D7CE, 0x1D7FF), (0x1DA00, 0x1DA36), (0x1DA3B, 0x1DA6C), (0x1DA75, 0x1DA75), (0x1DA84, 0x1DA84),
    (0x1DA87, 0x1DA8B), (0x1DA9B, 0x1DA9F), (0x1DAA1, 0x1DAAF), (0x1DF00, 0x1DF1E), (0x1DF25, 0x1DF2A),
    (0x1E000, 0x1E006), (0x1E008, 0x1E018), (0x1E01B, 0x1E021), (0x1E023, 0x1E024), (0x1E026, 0x1E02A),
    (0x1E030, 0x1E06D), (0x1E08F, 0x1E08F), (0x1E100, 0x1E12C), (0x1E130, 0x1E13D), (0x1E140, 0x1E149),
    (0x1E14E, 0x1E14E), (0x1E290, 0x1E2AE), (0x1E2C0, 0x1E2F9), (0x1E4D0, 0x1E4F9), (0x1E5D0, 0x1E5FA),
    (0x1E5FF, 0x1E5FF), (0x1E6C0, 0x1E6DE), (0x1E6E0, 0x1E6F5), (0x1E6FE, 0x1E6FF), (0x1E7E0, 0x1E7E6),
    (0x1E7E8, 0x1E7EB), (0x1E7ED, 0x1E7EE), (0x1E7F0, 0x1E7FE), (0x1E800, 0x1E8C4), (0x1E8C7, 0x1E8D6),
    (0x1E900, 0x1E94B), (0x1E950, 0x1E959), (0x1E95E, 0x1E95F), (0x1EC71, 0x1ECAB), (0x1ECAD, 0x1ECAF),
    (0x1ECB1, 0x1ECB4), (0x1ED01, 0x1ED2D), (0x1ED2F, 0x1ED3D), (0x1EE00, 0x1EE03), (0x1EE05, 0x1EE1F),
    (0x1EE21, 0x1EE22), (0x1EE24, 0x1EE24), (0x1EE27, 0x1EE27), (0x1EE29, 0x1EE32), (0x1EE34, 0x1EE37),
    (0x1EE39, 0x1EE39), (0x1EE3B, 0x1EE3B), (0x1EE42, 0x1EE42), (0x1EE47, 0x1EE47), (0x1EE49, 0x1EE49),
    (0x1EE4B, 0x1EE4B), (0x1EE4D, 0x1EE4F), (0x1EE51, 0x1EE52), (0x1EE54, 0x1EE54), (0x1EE57, 0x1EE57),
    (0x1EE59, 0x1EE59), (0x1EE5B, 0x1EE5B), (0x1EE5D, 0x1EE5D), (0x1EE5F, 0x1EE5F), (0x1EE61, 0x1EE62),
    (0x1EE64, 0x1EE64), (0x1EE67, 0x1EE6A), (0x1EE6C, 0x1EE72), (0x1EE74, 0x1EE77), (0x1EE79, 0x1EE7C),
    (0x1EE7E, 0x1EE7E), (0x1EE80, 0x1EE89), (0x1EE8B, 0x1EE9B), (0x1EEA1, 0x1EEA3), (0x1EEA5, 0x1EEA9),
    (0x1EEAB, 0x1EEBB), (0x1F100, 0x1F10C), (0x1FBF0, 0x1FBF9), (0x20000, 0x2A6DF), (0x2A700, 0x2B81D),
    (0x2B820, 0x2CEAD), (0x2CEB0, 0x2EBE0), (0x2EBF0, 0x2EE5D), (0x2F800, 0x2FA1D), (0x30000, 0x3134A),
    (0x31350, 0x33479), (0xE0100, 0xE01EF),
];

/// A letter of `[a-zA-Z]` under PCRE2's caseless `/iu`, which also takes the two letters
/// that fold to `s` and `k`.
fn letter(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\u{17f}' || c == '\u{212a}'
}

/// `AbstractLexer::scan` with `EmailLexer`'s patterns: a run of letters with an optional
/// `4` or `6`, one other character that is no ASCII, a run of digits, `\r\n`, `::`, one
/// whitespace, or one other character.
fn tokens(input: &str) -> Vec<(String, i32)> {
    let chars: Vec<char> = input.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let mut end = at + 1;
        if letter(c) {
            while end < chars.len() && letter(chars[end]) {
                end += 1;
            }
            if matches!(chars.get(end), Some('4' | '6')) {
                end += 1;
            }
        } else if c.is_ascii_digit() {
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
        } else if (c == '\r' && next == Some('\n')) || (c == ':' && next == Some(':')) {
            end += 1;
        }
        let value: String = chars[at..end].iter().collect();
        let kind = token_type(&value);
        found.push((value, kind));
        at = end;
    }
    found
}

/// `EmailLexer` after `setInput`: the tokens, the lookahead and the current and previous
/// tokens (`None` is its null token), and the values it records.
struct Lexer {
    tokens: Vec<(String, i32)>,
    position: usize,
    lookahead: Option<usize>,
    current: Option<usize>,
    previous: Option<usize>,
    recording: bool,
    accumulator: String,
}

impl Lexer {
    fn new(input: &str) -> Lexer {
        Lexer {
            tokens: tokens(input),
            position: 0,
            lookahead: None,
            current: None,
            previous: None,
            recording: false,
            accumulator: String::new(),
        }
    }

    fn kind(&self, token: Option<usize>) -> i32 {
        token.map_or(S_EMPTY, |at| self.tokens[at].1)
    }

    fn value(&self, token: Option<usize>) -> &str {
        token.map_or("", |at| self.tokens[at].0.as_str())
    }

    fn current_is(&self, kind: i32) -> bool {
        self.kind(self.current) == kind
    }

    fn previous_is(&self, kind: i32) -> bool {
        self.kind(self.previous) == kind
    }

    fn next_is(&self, kind: i32) -> bool {
        self.lookahead.is_some_and(|at| self.tokens[at].1 == kind)
    }

    /// `EmailLexer::moveNext`.
    fn move_next(&mut self) -> bool {
        if self.recording && self.previous.is_none() {
            let value = self.value(self.current).to_owned();
            self.accumulator.push_str(&value);
        }
        self.previous = self.current;
        self.current = self.lookahead;
        self.lookahead = if self.position < self.tokens.len() {
            self.position += 1;
            Some(self.position - 1)
        } else {
            None
        };
        if self.recording {
            let value = self.value(self.current).to_owned();
            self.accumulator.push_str(&value);
        }
        self.lookahead.is_some()
    }

    /// `EmailLexer::find`: a token of `kind` from the lookahead on.
    fn find(&self, kind: i32) -> bool {
        self.lookahead
            .is_some_and(|from| self.tokens[from..].iter().any(|token| token.1 == kind))
    }

    /// `PartParser::escaped`.
    fn escaped(&self) -> bool {
        self.previous_is(S_BACKSLASH) && !self.current_is(GENERIC)
    }
}

/// `$value` passes Laravel's `email` rule without parameters (P2R-906).
pub fn valid(value: &str) -> bool {
    if value.len() > 254 || value.contains(['\r', '\n']) {
        return false;
    }
    parsed(value, false)
}

/// `$value` passes `RFCValidation` alone, without the rule's length and line checks.
pub fn rfc_valid(value: &str) -> bool {
    parsed(value, false)
}

/// `$value` passes `MessageIDValidation`, which Symfony's `Address` asks first (P2R-918):
/// the left part allows no comment, and the right part refuses only quotes, a backtick,
/// `;`, `<` and `>` where `RFCValidation` allows only text, `-`, `.` and comments.
pub fn message_id_valid(value: &str) -> bool {
    parsed(value, true)
}

/// `EmailParser::parse`, or `MessageIDParser::parse` when `message_id` is set.
fn parsed(value: &str, message_id: bool) -> bool {
    let mut lexer = Lexer::new(value);
    if lexer.tokens.iter().any(|token| token.1 == INVALID) {
        return false;
    }
    // `hasAtToken`: the first token is no `@`.
    lexer.move_next();
    lexer.move_next();
    if lexer.current_is(S_AT) {
        return false;
    }
    local_part(&mut lexer, message_id) && domain_part(&mut lexer, message_id)
}

/// `LocalPart::parse`, or `IDLeftPart`'s when `message_id` is set.
fn local_part(lexer: &mut Lexer, message_id: bool) -> bool {
    lexer.accumulator.clear();
    lexer.recording = true;
    while !lexer.current_is(S_AT) && !lexer.current_is(S_EMPTY) {
        if lexer.current_is(S_DOT) && lexer.previous_is(S_EMPTY) {
            return false;
        }
        if lexer.current_is(S_DQUOTE) && !double_quote(lexer) {
            return false;
        }
        // `IDLeftPart::parseComments` refuses every comment.
        if (lexer.current_is(S_OPENPARENTHESIS) || lexer.current_is(S_CLOSEPARENTHESIS))
            && (message_id || !comment(lexer, false))
        {
            return false;
        }
        if lexer.current_is(S_DOT) && (lexer.next_is(S_DOT) || lexer.next_is(S_AT)) {
            return false;
        }
        if lexer.current_is(S_BACKSLASH) && lexer.next_is(GENERIC) {
            return false;
        }
        let kind = lexer.kind(lexer.current);
        if [
            S_COMMA,
            S_CLOSEBRACKET,
            S_OPENBRACKET,
            S_GREATERTHAN,
            S_LOWERTHAN,
            S_COLON,
            S_SEMICOLON,
            INVALID,
        ]
        .contains(&kind)
        {
            return false;
        }
        if !folding_white_space(lexer) {
            return false;
        }
        lexer.move_next();
    }
    lexer.recording = false;
    true
}

/// `FoldingWhiteSpace::parse`.
fn folding_white_space(lexer: &Lexer) -> bool {
    let fws =
        !lexer.escaped() && [S_SP, S_HTAB, S_CR, S_LF, CRLF].contains(&lexer.kind(lexer.current));
    if !fws {
        return true;
    }
    if lexer.current_is(CRLF) && !(lexer.next_is(S_SP) || lexer.next_is(S_HTAB)) {
        return false;
    }
    if lexer.current_is(S_CR) {
        return false;
    }
    if lexer.next_is(GENERIC) && !lexer.previous_is(S_AT) {
        return false;
    }
    !(lexer.current_is(S_LF) || lexer.current_is(C_NUL))
}

/// `DoubleQuote::checkDQUOTE`.
fn check_dquote(lexer: &Lexer) -> bool {
    if lexer.next_is(GENERIC) && lexer.previous_is(GENERIC) {
        return false;
    }
    lexer.find(S_DQUOTE)
}

/// `DoubleQuote::parse`.
fn double_quote(lexer: &mut Lexer) -> bool {
    if !check_dquote(lexer) {
        return false;
    }
    lexer.move_next();
    while !lexer.current_is(S_DQUOTE) && !lexer.current_is(S_EMPTY) {
        if lexer.current_is(S_BACKSLASH) && lexer.next_is(S_DQUOTE) {
            lexer.move_next();
        }
        lexer.move_next();
        if !lexer.escaped() && [C_NUL, S_HTAB, S_CR, S_LF].contains(&lexer.kind(lexer.current)) {
            return false;
        }
    }
    let after_backslash = lexer.previous_is(S_BACKSLASH);
    if after_backslash && !check_dquote(lexer) {
        return false;
    }
    lexer.next_is(S_AT) || after_backslash
}

/// `Comment::parse` with `LocalComment`, or with `DomainComment` in a domain.
fn comment(lexer: &mut Lexer, domain: bool) -> bool {
    let mut opened: i64 = 0;
    if lexer.current_is(S_OPENPARENTHESIS) {
        opened += 1;
        if !lexer.find(S_CLOSEPARENTHESIS) {
            return false;
        }
    }
    if lexer.current_is(S_CLOSEPARENTHESIS) {
        return false;
    }
    let mut more = true;
    loop {
        let go_on = if domain {
            !(opened == 0 && lexer.next_is(S_DOT))
        } else {
            !lexer.next_is(S_AT)
        };
        if !(go_on && more) {
            break;
        }
        if lexer.next_is(S_OPENPARENTHESIS) {
            opened += 1;
        }
        if lexer.next_is(S_CLOSEPARENTHESIS) {
            opened -= 1;
        }
        more = lexer.move_next();
    }
    if opened != 0 {
        return false;
    }
    if domain {
        lexer.next_is(S_DOT)
    } else {
        lexer.next_is(S_AT)
    }
}

/// `DomainPart::parse`, or `IDRightPart`'s when `message_id` is set.
fn domain_part(lexer: &mut Lexer, message_id: bool) -> bool {
    lexer.accumulator.clear();
    lexer.recording = true;
    lexer.move_next();
    if lexer.current_is(S_DOT) || lexer.current_is(S_HYPHEN) {
        return false;
    }
    if lexer.current_is(S_EMPTY) || (lexer.current_is(S_SP) && !lexer.next_is(GENERIC)) {
        return false;
    }
    if lexer.current_is(S_AT) {
        return false;
    }
    match domain_labels(lexer, message_id) {
        Some(true) => {}
        Some(false) => return false,
        // A domain literal, which ends the domain itself.
        None => {}
    }
    if lexer.previous_is(S_DOT) || lexer.previous_is(S_HYPHEN) || lexer.current_is(S_SP) {
        return false;
    }
    lexer.recording = false;
    lexer.accumulator.len() <= 253
}

/// `DomainPart::doParseDomainPart`: `Some` of its verdict, or `None` for a valid domain
/// literal, after which `parse` goes on as for a valid domain. `message_id` takes
/// `IDRightPart::validateTokens`.
fn domain_labels(lexer: &mut Lexer, message_id: bool) -> Option<bool> {
    let mut has_comments = false;
    let mut label = String::new();
    loop {
        if lexer.current_is(S_BACKSLASH) || lexer.current_is(S_SLASH) {
            return Some(false);
        }
        if lexer.current_is(S_OPENPARENTHESIS) || lexer.current_is(S_CLOSEPARENTHESIS) {
            has_comments = true;
            if !comment(lexer, true) {
                return Some(false);
            }
        }
        if lexer.current_is(S_DOT) && lexer.next_is(S_DOT) {
            return Some(false);
        }
        if lexer.current_is(S_OPENBRACKET) {
            if !lexer.find(S_CLOSEBRACKET) || !domain_literal(lexer) {
                return Some(false);
            }
            lexer.move_next();
            return if lexer.current_is(S_EMPTY) {
                None
            } else {
                Some(false)
            };
        }
        if lexer.current_is(S_DOT) {
            if label_too_long(&label) {
                return Some(false);
            }
            label.clear();
        }
        label.push_str(lexer.value(lexer.current));
        if !folding_white_space(lexer) {
            return Some(false);
        }
        if lexer.current_is(S_HYPHEN) && lexer.next_is(S_DOT) {
            return Some(false);
        }
        let kind = lexer.kind(lexer.current);
        let allowed = if message_id {
            ![S_DQUOTE, 39, 96, S_SEMICOLON, S_GREATERTHAN, S_LOWERTHAN].contains(&kind)
        } else {
            [GENERIC, S_HYPHEN, S_DOT].contains(&kind)
                || (has_comments && [S_OPENPARENTHESIS, S_CLOSEPARENTHESIS].contains(&kind))
        };
        if !allowed {
            return Some(false);
        }
        lexer.move_next();
        if lexer.current_is(S_EMPTY) {
            break;
        }
    }
    Some(!label_too_long(&label))
}

/// `DomainLiteral::parse`, of which only these checks fail.
fn domain_literal(lexer: &mut Lexer) -> bool {
    loop {
        if lexer.current_is(C_NUL) || lexer.next_is(S_OPENBRACKET) || lexer.next_is(S_CR) {
            return false;
        }
        if lexer.current_is(S_BACKSLASH) {
            return false;
        }
        if lexer.current_is(S_CLOSEBRACKET) {
            return true;
        }
        if !lexer.move_next() {
            return true;
        }
    }
}

/// `DomainPart::isLabelTooLong`: more than 63 bytes, or, for a label that is no ASCII,
/// what `idn_to_ascii` with `IDNA_DEFAULT` gives. ICU maps the text by UTS 46, without
/// the bidi and joiner checks, and splits it at its dots. It reports a label of more than
/// 63 bytes in its ASCII form, unless the label has a severe error. When the whole
/// ASCII form takes 255 bytes or more, PHP fills no `$idnaInfo`; the warning of the
/// read is an `ErrorException` under Laravel, so the address fails.
fn label_too_long(label: &str) -> bool {
    if label.is_ascii() {
        return label.len() > 63;
    }
    let mapper = ::icu_normalizer::uts46::Uts46MapperBorrowed::new();
    let mapped: String = mapper.map_normalize(label.chars()).collect();
    let mut bytes = 0;
    let mut too_long = false;
    for part in mapped.split('.') {
        let (written, long) = ascii_label(&mapper, part);
        bytes += written + 1;
        too_long |= long;
    }
    too_long || bytes > 255
}

/// The bytes of one mapped label in ICU's ASCII form, and whether ICU reports it as too
/// long. A severe error (a disallowed character, which the mapping turns into U+FFFD, or
/// a leading mark) keeps the label, with a U+FFFD in place of the mark, and is never too
/// long. A bad Punycode label is kept as ICU's `markBadACELabel` keeps it.
fn ascii_label(
    mapper: &::icu_normalizer::uts46::Uts46MapperBorrowed<'_>,
    part: &str,
) -> (usize, bool) {
    use ::icu_properties::props::{GeneralCategory, GeneralCategoryGroup};
    let category = ::icu_properties::CodePointMapData::<GeneralCategory>::new();
    let mark = |text: &str| {
        text.chars()
            .next()
            .filter(|&first| GeneralCategoryGroup::Mark.contains(category.get(first)))
    };
    if let Some(code) = part.strip_prefix("xn--") {
        let bad = code.is_empty()
            || (code.len() > 1 && code.ends_with('-'))
            || !part.is_ascii()
            || ::idna::punycode::decode_to_string(code).is_none_or(|decoded| {
                decoded.contains(['.', '\u{fffd}'])
                    || mark(&decoded).is_some()
                    || !mapper.map_normalize(decoded.chars()).eq(decoded.chars())
            });
        if !bad {
            return (part.len(), part.len() > 63);
        }
        // `markBadACELabel`: a label of letters, digits and hyphens only gets a U+FFFD
        // after it; any other label is kept and is too long as ASCII of over 63 bytes.
        if part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return (part.len() + 3, false);
        }
        return (part.len(), part.is_ascii() && part.len() > 63);
    }
    if let Some(first) = mark(part) {
        return (part.len() + 3 - first.len_utf8(), false);
    }
    if part.contains('\u{fffd}') {
        return (part.len(), false);
    }
    if part.is_ascii() {
        return (part.len(), part.len() > 63);
    }
    let written = 4 + ::idna::punycode::encode_str(part).map_or(0, |code| code.len());
    (written, written > 63)
}
