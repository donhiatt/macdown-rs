//! Editor → preview scroll sync: a port of `syncScrollers` in MPDocument.m.
//!
//! The editor's headers/images and the preview's matching elements are the
//! reference points; the preview is scrolled to the same fraction between the
//! same two references. Both documents are aligned at mid-screen except near
//! the top and bottom.

use macdown_core::anchors::Anchor;

/// Editor-side geometry, all in the same (logical pixel) units.
pub struct EditorMetrics<'a> {
    /// Vertical centre of each anchor line, in content coordinates.
    pub header_ys: &'a [f32],
    pub content_height: f32,
    pub visible_height: f32,
    pub scroll_y: f32,
}

/// Preview-side geometry, reported by the page.
pub struct PreviewMetrics<'a> {
    /// Top of each `h1..h6, img:only-child`, in document coordinates.
    pub header_ys: &'a [f32],
    pub content_height: f32,
    pub visible_height: f32,
}

/// Keeps only the anchors that the original keeps: those that can actually
/// be scrolled to (not inside the last screenful).
pub fn filter_header_ys(ys: impl IntoIterator<Item = f32>, content_height: f32, visible_height: f32) -> Vec<f32> {
    let limit = content_height.ceil() - visible_height.ceil();
    ys.into_iter().filter(|y| *y <= limit).collect()
}

/// Y (document coordinates) the preview should be scrolled to.
pub fn preview_scroll_y(e: &EditorMetrics, p: &PreviewMetrics) -> f32 {
    let editor_content = e.content_height.ceil();
    let editor_visible = e.visible_height.ceil();
    let preview_content = p.content_height.ceil();
    let preview_visible = p.visible_height.ceil();
    let curr = e.scroll_y;

    let ratio = |v: f32| if editor_visible > 0.0 { v / editor_visible } else { 0.0 };
    let top_taper = ratio(curr).clamp(0.0, 1.0);
    let bottom_taper = 1.0 - ratio(curr - editor_content + 2.0 * editor_visible).clamp(0.0, 1.0);
    let adjust = top_taper * bottom_taper * editor_visible / 2.0;

    // -1 means "before the first header".
    let mut rel: i64 = -1;
    let mut min_y = 0.0f32;
    let mut max_y = 0.0f32;
    for &h in e.header_ys {
        let y = h - adjust;
        if y < curr {
            rel += 1;
            min_y = y;
        } else if max_y == 0.0 && y < editor_content - editor_visible {
            max_y = y;
        }
    }

    let mut to_end = false;
    if max_y == 0.0 {
        max_y = editor_content - editor_visible + adjust;
        to_end = true;
    }

    let curr_rel = (curr - min_y).max(0.0);
    let span = max_y - min_y;
    let fraction = if span > 0.0 { (curr_rel / span).clamp(0.0, 1.0) } else { 0.0 };

    let mut top = 0.0;
    let mut bottom = preview_content - preview_visible;
    if rel >= 0 && (rel as usize) < p.header_ys.len() {
        top = p.header_ys[rel as usize].floor() - adjust;
    }
    if !to_end && ((rel + 1) as usize) < p.header_ys.len() {
        bottom = p.header_ys[(rel + 1) as usize].ceil() - adjust;
    }
    (top + (bottom - top) * fraction).max(0.0)
}

/// Vertical centres of anchors from a laid-out galley.
pub fn editor_header_ys(galley: &eframe::egui::Galley, anchors: &[Anchor]) -> Vec<f32> {
    anchors
        .iter()
        .map(|a| {
            let first = galley.pos_from_cursor(eframe::egui::text::CCursor::new(a.start));
            let last = galley.pos_from_cursor(eframe::egui::text::CCursor::new(a.start + a.len));
            // Midpoint of the (possibly wrapped) line, like boundingRect midY.
            (first.min.y + last.max.y) / 2.0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e<'a>(ys: &'a [f32], scroll: f32) -> EditorMetrics<'a> {
        EditorMetrics { header_ys: ys, content_height: 2000.0, visible_height: 500.0, scroll_y: scroll }
    }
    fn p(ys: &[f32]) -> PreviewMetrics<'_> {
        PreviewMetrics { header_ys: ys, content_height: 4000.0, visible_height: 800.0 }
    }

    #[test]
    fn top_and_bottom_are_pinned() {
        let eh = [300.0, 900.0];
        let ph = [500.0, 1800.0];
        assert_eq!(preview_scroll_y(&e(&eh, 0.0), &p(&ph)), 0.0);
        let end = preview_scroll_y(&e(&eh, 1500.0), &p(&ph));
        assert!((end - 3200.0).abs() < 1.0, "{end}");
    }

    #[test]
    fn interpolates_between_headers() {
        // Away from the edges adjust = visible/2 = 250.
        let eh = [600.0, 1000.0]; // effective 350, 750
        let ph = [1000.0, 2000.0]; // effective 750, 1750
        // scroll 550: between 350 and 750 → fraction 0.5 → 750 + 500 = 1250
        let y = preview_scroll_y(&e(&eh, 550.0), &p(&ph));
        assert!((y - 1250.0).abs() < 1.0, "{y}");
    }

    #[test]
    fn no_headers_scales_whole_document() {
        let y = preview_scroll_y(&e(&[], 750.0), &p(&[]));
        // adjust = 250; max = 1500+250; fraction 750/1750; end = 3200
        let want = 3200.0 * (750.0 / 1750.0);
        assert!((y - want).abs() < 1.0, "{y} vs {want}");
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let m = EditorMetrics { header_ys: &[], content_height: 0.0, visible_height: 0.0, scroll_y: 0.0 };
        let pm = PreviewMetrics { header_ys: &[], content_height: 0.0, visible_height: 0.0 };
        assert!(preview_scroll_y(&m, &pm).is_finite());
    }

    #[test]
    fn filter_drops_last_screen() {
        assert_eq!(filter_header_ys([100.0, 1400.0, 1600.0], 2000.0, 500.0), vec![100.0, 1400.0]);
    }
}
