//! Reusable backdrop-blur storage and acrylic panel compositing.

use super::raster::{
    RoundedRect, blend_pixel, fill_rounded_rect, rgb_offset, rounded_rect_coverage, tint_span,
};

#[cfg(test)]
const ACRYLIC_BLUR_RADIUS: u32 = 12;

#[derive(Default)]
pub(super) struct AcrylicScratch {
    prefix: Vec<u32>,
    horizontal: Vec<u8>,
    blurred: Vec<u8>,
    column_sums: Vec<u32>,
}
#[allow(clippy::too_many_arguments)]
pub(super) fn fill_acrylic_rounded_rect(
    frame: &mut [u8],
    width: u32,
    height: u32,
    rect: RoundedRect,
    color: [u8; 3],
    alpha: u8,
    blur_radius: u32,
    scratch: &mut AcrylicScratch,
) {
    if !blur_rounded_rect_impl(
        frame,
        width,
        height,
        rect,
        blur_radius,
        Some((color, alpha)),
        scratch,
    ) {
        fill_rounded_rect(frame, width, height, rect, color, alpha);
    }
}

#[cfg(test)]
fn blur_rounded_rect(
    frame: &mut [u8],
    width: u32,
    height: u32,
    rect: RoundedRect,
    radius: u32,
    scratch: &mut AcrylicScratch,
) {
    blur_rounded_rect_impl(frame, width, height, rect, radius, None, scratch);
}

#[allow(clippy::too_many_arguments)]
fn blur_rounded_rect_impl(
    frame: &mut [u8],
    width: u32,
    height: u32,
    rect: RoundedRect,
    radius: u32,
    tint: Option<([u8; 3], u8)>,
    scratch: &mut AcrylicScratch,
) -> bool {
    if width == 0 || height == 0 || rect.width <= 0.0 || rect.height <= 0.0 || radius == 0 {
        return false;
    }

    let min_x = rect.x.floor().max(0.0) as u32;
    let max_x = (rect.x + rect.width).ceil().min(f64::from(width)) as u32;
    let min_y = rect.y.floor().max(0.0) as u32;
    let max_y = (rect.y + rect.height).ceil().min(f64::from(height)) as u32;
    if min_x >= max_x || min_y >= max_y {
        return false;
    }

    let sample_left = min_x.saturating_sub(radius);
    let sample_top = min_y.saturating_sub(radius);
    let sample_right = max_x.saturating_add(radius).min(width);
    let sample_bottom = max_y.saturating_add(radius).min(height);
    let sample_width = sample_right.saturating_sub(sample_left);
    let sample_height = sample_bottom.saturating_sub(sample_top);
    if sample_width == 0 || sample_height == 0 {
        return false;
    }

    let sample_len = (sample_width as usize)
        .saturating_mul(sample_height as usize)
        .saturating_mul(3);
    let AcrylicScratch {
        prefix,
        horizontal,
        blurred,
        column_sums,
    } = scratch;
    horizontal.resize(sample_len, 0);
    blurred.resize(sample_len, 0);
    let stride = sample_width as usize * 3;
    prefix.resize(stride + 3, 0);
    for (row, out) in horizontal.chunks_exact_mut(stride).enumerate() {
        let start = rgb_offset(width, sample_left, sample_top + row as u32);
        horizontal_box_blur_row(&frame[start..start + stride], out, radius as usize, prefix);
    }
    vertical_box_blur_rgb(
        horizontal,
        blurred,
        sample_width,
        sample_height,
        radius,
        column_sums,
    );

    for y in min_y..max_y {
        let span = rect.solid_span(y, min_x, max_x);
        let src = rgb_offset(sample_width, span.start - sample_left, y - sample_top);
        let start = rgb_offset(width, span.start, y);
        let end = rgb_offset(width, span.end, y);
        let row = &mut frame[start..end];
        row.copy_from_slice(&blurred[src..src + row.len()]);
        if let Some((color, alpha)) = tint {
            tint_span(row, color, alpha);
        }
        for x in (min_x..span.start).chain(span.end..max_x) {
            let coverage = rounded_rect_coverage(f64::from(x) + 0.5, f64::from(y) + 0.5, rect);
            if coverage <= 0.0 {
                continue;
            }

            let source_offset = rgb_offset(sample_width, x - sample_left, y - sample_top);
            let target_offset = rgb_offset(width, x, y);
            let blurred_pixel = [
                blurred[source_offset],
                blurred[source_offset + 1],
                blurred[source_offset + 2],
            ];
            blend_pixel(
                frame,
                target_offset,
                blurred_pixel,
                (coverage * 255.0).round() as u8,
            );
            if let Some((color, alpha)) = tint {
                blend_pixel(
                    frame,
                    target_offset,
                    color,
                    (coverage * f64::from(alpha)).round() as u8,
                );
            }
        }
    }
    true
}

// For n <= 256, rounding the reciprocal up adds less than 1/n to
// sum/n (sum <= 255*n). Truncation therefore gives exact integer division.
fn reciprocal(count: u32) -> u32 {
    assert!((1..=256).contains(&count));
    (1_u32 << 24).div_ceil(count)
}

fn horizontal_box_blur_row(source: &[u8], target: &mut [u8], radius: usize, prefix: &mut [u32]) {
    // Prefix sums let adjacent windows be averaged independently. The
    // initial zero RGB triplet is retained when reusing the scratch row.
    let mut total = [0_u32; 3];
    for (pixel, sum) in source
        .as_chunks::<3>()
        .0
        .iter()
        .zip(prefix[3..].as_chunks_mut::<3>().0)
    {
        for c in 0..3 {
            total[c] += u32::from(pixel[c]);
        }
        *sum = total;
    }
    let width = source.len() / 3;
    let left = radius.min(width);
    let right = width.saturating_sub(radius).max(left);
    if left < right {
        let scale = reciprocal((2 * radius + 1) as u32);
        let offset = (2 * radius + 1) * 3;
        for ((out, &a), &b) in target[left * 3..right * 3]
            .iter_mut()
            .zip(prefix.iter())
            .zip(&prefix[offset..])
        {
            *out = (((b - a) * scale) >> 24) as u8;
        }
    }
    for x in (0..left).chain(right..width) {
        let lo = x.saturating_sub(radius);
        let hi = (x + radius + 1).min(width);
        for c in 0..3 {
            target[x * 3 + c] =
                ((prefix[hi * 3 + c] - prefix[lo * 3 + c]) / (hi - lo) as u32) as u8;
        }
    }
}

// Maintain one running sum per channel and column. Scanning contiguous
// rows avoids striding through the entire panel for each pixel column.
fn vertical_box_blur_rgb(
    source: &[u8],
    target: &mut [u8],
    width: u32,
    height: u32,
    radius: u32,
    sums: &mut Vec<u32>,
) {
    let stride = width as usize * 3;
    let height = height as usize;
    let radius = radius as usize;
    sums.resize(stride, 0);
    sums.fill(0);
    let mut bottom = 0;
    for y in 0..height {
        while bottom < (y + radius + 1).min(height) {
            let start = bottom * stride;
            for (sum, &value) in sums.iter_mut().zip(&source[start..start + stride]) {
                *sum += u32::from(value);
            }
            bottom += 1;
        }
        let top = y.saturating_sub(radius);
        if top > 0 {
            for (sum, &value) in sums
                .iter_mut()
                .zip(&source[(top - 1) * stride..top * stride])
            {
                *sum -= u32::from(value);
            }
        }
        let scale = reciprocal((bottom - top) as u32);
        for (out, &sum) in target[y * stride..(y + 1) * stride]
            .iter_mut()
            .zip(sums.iter())
        {
            *out = ((sum * scale) >> 24) as u8;
        }
    }
}

#[cfg(test)]
#[path = "tests/acrylic.rs"]
mod tests;
