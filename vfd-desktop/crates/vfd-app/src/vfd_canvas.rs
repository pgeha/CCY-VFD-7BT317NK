use crate::vfd_font::{
    G6_MATRIX_GROUPS, ICON_3D, ICON_CLOCK, ICON_REC, ICON_WIFI, font_mask, is_g6_group_on,
    is_seg_on,
};
use gpui_kit::*;

#[derive(Debug, Clone)]
pub struct VfdPreviewState {
    pub text: String,
    pub colons: u8,
    pub icon_mask: u32,
    pub brightness: u8,
    pub power: bool,
    pub led_on: bool,
    pub mode_label: String,
}

impl Default for VfdPreviewState {
    fn default() -> Self {
        Self {
            text: "123456".to_string(),
            colons: 0x03,
            icon_mask: ICON_CLOCK | ICON_WIFI,
            brightness: 7,
            power: true,
            led_on: false,
            mode_label: "CLOCK".to_string(),
        }
    }
}

fn vfd_glow_color(brightness: u8, power: bool) -> Hsla {
    if !power {
        return hsla(174.0 / 360.0, 0.30, 0.12, 0.35);
    }
    // 1..=7 档对应固件 CIE L* 感知均匀曲线，预览明度做等距映射
    let t = (brightness.clamp(1, 7) - 1) as f32 / 6.0; // 0.0 .. 1.0
    let lightness = 0.24 + 0.42 * t;
    let alpha = 0.42 + 0.58 * t;
    hsla(172.0 / 360.0, 0.95, lightness, alpha)
}

fn vfd_dim_color() -> Hsla {
    hsla(185.0 / 360.0, 0.28, 0.12, 0.55)
}

fn render_g6_matrix(icon_mask: u32, on_color: Hsla, off_color: Hsla, power: bool) -> impl IntoElement {
    let mut rows = div().flex().flex_col().gap(px(3.0)).justify_center();
    for row in G6_MATRIX_GROUPS {
        let mut r = div().flex().flex_row().gap(px(3.0));
        for grp in row {
            if grp < 0 {
                r = r.child(div().w(px(7.0)).h(px(6.0)));
            } else {
                let on = power && is_g6_group_on(icon_mask, grp);
                r = r.child(
                    div()
                        .w(px(7.0))
                        .h(px(6.0))
                        .rounded(px(1.5))
                        .bg(if on { on_color } else { off_color }),
                );
            }
        }
        rows = rows.child(r);
    }
    div()
        .px(px(10.0))
        .py(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .child(rows)
}

/// 渲染单个 21 段 7-BT-317NK 字符位（严格对应 `屏幕引脚图.png` 0..19 段）
fn render_digit(ch: char, on_color: Hsla, off_color: Hsla, power: bool) -> impl IntoElement {
    let mask = if power { font_mask(ch) } else { 0 };
    let c = |seg: u8| -> Hsla {
        if power && is_seg_on(mask, seg) {
            on_color
        } else {
            off_color
        }
    };

    // 尺寸常量（总宽 62px，总高 104px）
    let seg_box = |x: f32, y: f32, w: f32, h: f32, seg: u8| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .rounded(px(1.5))
            .bg(c(seg))
    };

    div()
        .relative()
        .w(px(62.0))
        .h(px(104.0))
        // 顶排: 0(左), 1(中长), 2(右)
        .child(seg_box(4.0, 2.0, 11.0, 7.0, 0))
        .child(seg_box(18.0, 2.0, 26.0, 7.0, 1))
        .child(seg_box(47.0, 2.0, 11.0, 7.0, 2))
        // 上竖排 5 笔: 3, 4, 5, 6, 7
        .child(seg_box(4.0, 13.0, 8.0, 32.0, 3))
        .child(seg_box(15.5, 13.0, 7.0, 32.0, 4))
        .child(seg_box(27.0, 13.0, 8.0, 32.0, 5))
        .child(seg_box(39.5, 13.0, 7.0, 32.0, 6))
        .child(seg_box(50.0, 13.0, 8.0, 32.0, 7))
        // 中横排: 8, 9, 10
        .child(seg_box(14.0, 48.0, 11.0, 7.0, 8))
        .child(seg_box(27.0, 48.0, 8.0, 7.0, 9))
        .child(seg_box(37.0, 48.0, 11.0, 7.0, 10))
        // 下竖排 5 笔: 11, 12, 13, 14, 15
        .child(seg_box(4.0, 58.0, 8.0, 32.0, 11))
        .child(seg_box(15.5, 58.0, 7.0, 32.0, 12))
        .child(seg_box(27.0, 58.0, 8.0, 32.0, 13))
        .child(seg_box(39.5, 58.0, 7.0, 32.0, 14))
        .child(seg_box(50.0, 58.0, 8.0, 32.0, 15))
        // 底排: 16, 17(左), 18(中), 17(右), 19
        .child(seg_box(4.0, 94.0, 9.0, 7.0, 16))
        .child(seg_box(15.0, 94.0, 10.0, 7.0, 17))
        .child(seg_box(27.5, 94.0, 7.0, 7.0, 18))
        .child(seg_box(37.0, 94.0, 10.0, 7.0, 17))
        .child(seg_box(49.0, 94.0, 9.0, 7.0, 19))
}

fn render_colon(on: bool, on_color: Hsla, off_color: Hsla) -> impl IntoElement {
    let col = if on { on_color } else { off_color };
    div()
        .w(px(14.0))
        .h(px(104.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(22.0))
        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(col))
        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(col))
}

fn render_right_icons(icon_mask: u32, on_color: Hsla, off_color: Hsla, power: bool) -> impl IntoElement {
    let rec = power && (icon_mask & ICON_REC) != 0;
    let clk = power && (icon_mask & ICON_CLOCK) != 0;
    let d3 = power && (icon_mask & ICON_3D) != 0;
    let wifi = power && (icon_mask & ICON_WIFI) != 0;

    let badge = |label: &'static str, active: bool, is_rec: bool| {
        let color = if active {
            if is_rec {
                hsla(4.0 / 360.0, 0.90, 0.62, 1.0)
            } else {
                on_color
            }
        } else {
            off_color
        };
        div()
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .text_color(color)
            .child(label)
    };

    div()
        .w(px(62.0))
        .h(px(104.0))
        .pl(px(8.0))
        .flex()
        .flex_col()
        .justify_between()
        .items_start()
        .py(px(4.0))
        .child(badge("● REC", rec, true))
        .child(badge("◷ CLK", clk, false))
        .child(badge("  3D", d3, false))
        .child(badge(" WIFI", wifi, false))
}

/// 完整的 1:1 7-BT-317NK 真空荧光屏模拟组件
pub fn render_vfd_tube(state: &VfdPreviewState) -> impl IntoElement {
    let on_color = vfd_glow_color(state.brightness, state.power);
    let off_color = vfd_dim_color();
    let chars: Vec<char> = state
        .text
        .chars()
        .chain(std::iter::repeat(' '))
        .take(6)
        .collect();

    let c1_on = state.power && (state.colons & 0x01) != 0;
    let c2_on = state.power && (state.colons & 0x02) != 0;

    let led_color = if state.led_on {
        hsla(142.0 / 360.0, 0.90, 0.56, 1.0)
    } else {
        hsla(185.0 / 360.0, 0.15, 0.22, 0.8)
    };

    div()
        .w_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(hsla(175.0 / 360.0, 0.45, 0.24, 0.85))
        .bg(rgb(0x061013))
        .px(px(20.0))
        .py(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        // 顶部状态细条
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(hsla(175.0 / 360.0, 0.35, 0.62, 0.9))
                .child(format!("FUTABA 7-BT-317NK · {}", state.mode_label))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(format!(
                            "亮度 {}/7 · {}",
                            state.brightness.clamp(1, 7),
                            if state.power { "ON" } else { "OFF" }
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(led_color))
                                .child("LED15"),
                        ),
                ),
        )
        // 荧光管玻璃内腔
        .child(
            div()
                .w_full()
                .rounded(px(10.0))
                .border_1()
                .border_color(hsla(176.0 / 360.0, 0.40, 0.18, 0.9))
                .bg(rgb(0x040b0e))
                .px(px(16.0))
                .py(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(render_g6_matrix(state.icon_mask, on_color, off_color, state.power))
                .child(render_digit(chars[0], on_color, off_color, state.power))
                .child(render_digit(chars[1], on_color, off_color, state.power))
                .child(render_colon(c1_on, on_color, off_color))
                .child(render_digit(chars[2], on_color, off_color, state.power))
                .child(render_digit(chars[3], on_color, off_color, state.power))
                .child(render_colon(c2_on, on_color, off_color))
                .child(render_digit(chars[4], on_color, off_color, state.power))
                .child(render_digit(chars[5], on_color, off_color, state.power))
                .child(render_right_icons(state.icon_mask, on_color, off_color, state.power)),
        )
}
