/// 1:1 复刻 CCY-VFD-7BT317NK 固件 `gui_fount.cpp` 的 21 段码字库与 G6 图标/点阵映射
/// 每位字符使用 24-bit 掩码:
///   byte0 = (mask >> 16) & 0xFF  -> 段 0..7   (bit 0 = seg 0 ... bit 7 = seg 7)
///   byte1 = (mask >>  8) & 0xFF  -> 段 8..15  (bit 0 = seg 8 ... bit 7 = seg 15)
///   byte2 = (mask      ) & 0xFF  -> 段 16..20 (bit 0 = seg 16 .. bit 4 = seg 20 冒号/小数点)

pub const ICON_REC: u32 = 0x0000_0200;
pub const ICON_CLOCK: u32 = 0x0000_0400;
pub const ICON_3D: u32 = 0x0000_0800;
pub const ICON_WIFI: u32 = 0x0000_1000;

pub const G6_ANNO_FRAMES: [u32; 9] = [
    0x10_0000, // style 4 (seg 4)
    0x20_0000, // style 5 (seg 5)
    0x40_0000, // style 6 (seg 6)
    0x01_0000, // style 1 (seg 0)
    0x04_0000, // style 2 (seg 2)
    0x08_0000, // style 3 (seg 3)
    0x80_0000, // style 7 (seg 7)
    0x02_0000, // style 8 (seg 1)
    0x00_0100, // style 9 (seg 8)
];

pub const G6_ALL_MATRIX: u32 = 0xFF_0100;

/// 与固件 `gui_fount.cpp` 完全一致的 ASCII 33 ('!') .. 96 ('`') 64 字符字库
const FONTS: [u32; 64] = [
    0x202204, // !
    0x300000, // "
    0x505700, // #
    0x2fa70f, // $
    0x451209, // %
    0x1bca0f, // &
    0x100000, // '
    0x090807, // (
    0x84800e, // )
    0x707700, // *
    0x202700, // +
    0x008000, // ,
    0x000700, // -
    0x000008, // .
    0x441201, // /
    0xcf980f, // 0
    0x848008, // 1
    0x870f0f, // 2
    0x47870f, // 3
    0x8d8708, // 4
    0x0f870f, // 5
    0x0f8f0f, // 6
    0x8f8008, // 7
    0x8f8f0f, // 8
    0x8f870f, // 9
    0x202000, // :
    0x202001, // ;
    0x404100, // <
    0x07000f, // =
    0x101200, // >
    0x472204, // ?
    0x8f1f07, // @
    0x8f8f09, // A
    0xa7a60f, // B
    0x0f080f, // C
    0xa7a20f, // D
    0x0f0f0f, // E
    0x0f0f01, // F
    0x0f8c0f, // G
    0x8d8f09, // H
    0x27220f, // I
    0x222a05, // J
    0x4d4b09, // K
    0x09080f, // L
    0xdd8a09, // M
    0x9dca09, // N
    0x8f880f, // O
    0x8f0f01, // P
    0x8fc80f, // Q
    0x8f4f09, // R
    0x0f870f, // S
    0x272204, // T
    0x8d880f, // U
    0x552200, // V
    0x8dda09, // W
    0x555209, // X
    0x552204, // Y
    0x47120f, // Z
    0x0f080f, // [
    0x114208, // \
    0x87800f, // ]
    0x205000, // ^
    0x00000f, // _
    0x100000, // `
];

pub fn font_mask(ch: char) -> u32 {
    let b = ch.to_ascii_uppercase() as u32;
    if b == b' ' as u32 {
        return 0;
    }
    if (33..=96).contains(&b) {
        FONTS[(b - 33) as usize]
    } else {
        0
    }
}

/// 判断某字符的指定物理段号 `seg` (0..=20) 是否点亮
pub fn is_seg_on(mask: u32, seg: u8) -> bool {
    let byte = match seg {
        0..=7 => ((mask >> 16) & 0xFF) as u8,
        8..=15 => ((mask >> 8) & 0xFF) as u8,
        16..=20 => (mask & 0xFF) as u8,
        _ => return false,
    };
    let bit = seg % 8;
    (byte & (1 << bit)) != 0
}

/// 左侧 G6 7x9 点阵（按 `屏幕引脚图.png` 的 0..=8 组号精确还原，-1 表示无点）
pub const G6_MATRIX_GROUPS: [[i8; 7]; 9] = [
    [-1, -1, -1, 0, -1, -1, -1],
    [3, 3, 2, 5, 1, 3, 3],
    [3, 3, 5, 5, 5, 3, 3],
    [3, 6, 5, 5, 5, 7, 3],
    [6, 6, 5, 5, 5, 7, 7],
    [3, 3, 2, 2, 2, 4, 3],
    [6, 6, 5, 5, 5, 6, 6],
    [6, 6, 5, 5, 8, 6, 6],
    [-1, -1, -1, 0, -1, -1, -1],
];

/// 判断 G6 图标/点阵区某组 `group` (0..=8) 是否点亮
pub fn is_g6_group_on(icon_mask: u32, group: i8) -> bool {
    if group < 0 {
        return false;
    }
    is_seg_on(icon_mask, group as u8)
}
