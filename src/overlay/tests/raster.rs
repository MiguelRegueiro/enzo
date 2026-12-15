use super::*;
use crate::overlay::style::TEXT_COLOR;

#[test]
fn rounded_rect_stroke_preserves_inner_pixels() {
    let width = 32;
    let height = 20;
    let mut frame = vec![20_u8; (width * height * 3) as usize];

    stroke_rounded_rect(
        &mut frame,
        width,
        height,
        RoundedRect {
            x: 4.0,
            y: 4.0,
            width: 24.0,
            height: 12.0,
            radius: 3.0,
        },
        2.0,
        TEXT_COLOR,
        255,
    );

    let border = rgb_offset(width, 4, 10);
    assert_eq!(&frame[border..border + 3], &TEXT_COLOR);

    let inner = rgb_offset(width, 16, 10);
    assert_eq!(&frame[inner..inner + 3], &[20, 20, 20]);
}

#[test]
fn solid_spans_match_per_pixel_coverage_on_clipped_and_fractional_rects() {
    let (width, height) = (52, 33);
    let source: Vec<u8> = (0..width * height * 3).map(|i| (i * 37) as u8).collect();
    for (x, y, w, h, radius) in [
        (2.25, 1.5, 43.1, 22.9, 4.0),
        (-9.0, -2.0, 76.0, 38.0, 7.0),
        (1.0, 4.0, 10.0, 2.0, 12.0),
        (55.0, 1.0, 3.0, 9.0, 0.0),
    ] {
        let rect = RoundedRect {
            x,
            y,
            width: w,
            height: h,
            radius,
        };
        for alpha in [0, 114, 178, 255] {
            let mut actual = source.clone();
            let mut expected = source.clone();
            fill_rounded_rect(&mut actual, width, height, rect, TEXT_COLOR, alpha);
            for row in 0..height {
                for col in 0..width {
                    let coverage =
                        rounded_rect_coverage(f64::from(col) + 0.5, f64::from(row) + 0.5, rect);
                    blend_pixel(
                        &mut expected,
                        rgb_offset(width, col, row),
                        TEXT_COLOR,
                        (coverage * f64::from(alpha)).round() as u8,
                    );
                }
            }
            assert_eq!(actual, expected);
        }
    }
}
