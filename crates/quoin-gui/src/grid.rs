//! Virtualized grid painter: only the visible rows and columns are touched, whatever the table size.
use crate::completion::Completion;
use crate::model::Doc;
use crate::theme::Palette;
use quoin_core::SortKind;
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

pub const ROW_H: f32 = 32.0; // tokens [layout] grid_row_v2 (redesign B+C)
pub const HEADER_H: f32 = 36.0;
pub const GROUP_H: f32 = 20.0;
pub const BAR: f32 = 14.0;
pub const FONT: f32 = 13.0;

#[derive(Default)]
pub struct GridOut { pub header_menu_sort: Option<(usize, bool)>, pub cell_menu: Option<crate::keymap::Action>, pub focus_lost_edit: bool, pub frame_cells: usize, pub edit_ended: bool }

struct Layout { gutter_w: f32, body: Rect, frozen_w: f32 }

fn col_x(doc: &Doc, lay: &Layout, j: usize, offs: &[f32]) -> f32 {
    // offs: prefix sums of widths; frozen cols are not scrolled
    if j < doc.frozen() { lay.body.left() + offs[j] } else { lay.body.left() + lay.frozen_w + (offs[j] - lay.frozen_w) - doc.scroll_x }
}

/// Width of the completion popup: its longest row, at least 160 px, at most half the window.
pub fn popup_width(item_widths: &[f32], window_w: f32) -> f32 {
    let longest = item_widths.iter().copied().fold(0.0_f32, f32::max);
    longest.min(window_w / 2.0).max(160.0)
}

/// Cell padding on each side (mockup td: padding 0 12px): left text, pills and right-aligned numbers keep it from the cell edge.
pub const CELL_PAD: f32 = 12.0;
/// How many characters a cell of width `w` shows before "…" (after its padding).
pub fn max_chars(w: f32, char_w: f32) -> usize { (((w - 2.0 * CELL_PAD) / char_w) as usize).max(1) }
/// Horizontal span of a bad value's wavy line: under the text (or the whole pill), 5 px in from the cell, never past it.
pub fn wavy_span(cell_x: f32, cell_w: f32, text_w: f32, pill: bool) -> (f32, f32) {
    let x0 = cell_x + CELL_PAD;
    let want = if pill { text_w + 16.0 } else { text_w };
    (x0, (x0 + want).min(cell_x + cell_w - CELL_PAD).max(x0 + 3.0))
}

pub fn show(ui: &mut egui::Ui, doc: &mut Doc, p: &Palette, char_w: f32, out: &mut GridOut) {
    let rect = ui.available_rect_before_wrap();
    let nrows = doc.nrows(); let ncols = doc.ncols();
    let gutter_w = ((nrows.max(1).to_string().len() as f32) * char_w + 22.0).max(44.0);
    let gband = if doc.has_groups() { GROUP_H } else { 0.0 };
    let htop = rect.top() + gband;
    let body = Rect::from_min_max(Pos2::new(rect.left() + gutter_w, htop + HEADER_H), Pos2::new(rect.right() - BAR, rect.bottom() - BAR));
    if nrows > 0 {
        let f0 = (doc.scroll_y / ROW_H as f64) as usize;
        let ctx = ui.ctx().clone();
        doc.fit_columns(f0..(f0 + 60).min(nrows), char_w, &|s, size| ctx.fonts_mut(|f| f.layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::PLACEHOLDER).size().x));
    }
    let mut offs: Vec<f32> = Vec::with_capacity(ncols + 1);
    let mut acc = 0.0f32; offs.push(0.0);
    for j in 0..ncols { acc += doc.col_width(j); offs.push(acc) }
    let total_w = acc;
    let frozen_w = offs[doc.frozen().min(ncols)];
    let lay = Layout { gutter_w, body, frozen_w };
    let content_h = nrows as f64 * ROW_H as f64;
    let max_y = (content_h - body.height() as f64).max(0.0);
    let max_x = (total_w - body.width()).max(0.0);

    let resp = ui.allocate_rect(Rect::from_min_max(Pos2::new(body.left(), body.top()), Pos2::new(body.right(), body.bottom())), Sense::click_and_drag());
    ui.allocate_rect(rect, Sense::hover());
    if resp.hovered() || ui.rect_contains_pointer(rect) {
        let d = ui.input(|i| i.smooth_scroll_delta);
        doc.scroll_y -= d.y as f64; doc.scroll_x -= d.x;
    }
    if let Some(px) = auto_scroll() { doc.scroll_y += px; if doc.scroll_y > max_y { doc.scroll_y = 0.0 } ui.ctx().request_repaint() }
    doc.scroll_y = doc.scroll_y.clamp(0.0, max_y); doc.scroll_x = doc.scroll_x.clamp(0.0, max_x);

    // keep cursor visible
    if doc.reveal {
        doc.reveal = false;
        let (r, c) = doc.cursor();
        let top = r as f64 * ROW_H as f64;
        if top < doc.scroll_y { doc.scroll_y = top } else if top + ROW_H as f64 > doc.scroll_y + body.height() as f64 { doc.scroll_y = top + ROW_H as f64 - body.height() as f64 }
        if c >= doc.frozen() {
            let (l, rr) = (offs[c] - frozen_w, offs[c + 1] - frozen_w);
            let vis_w = body.width() - frozen_w;
            if l < doc.scroll_x { doc.scroll_x = l } else if rr > doc.scroll_x + vis_w { doc.scroll_x = rr - vis_w }
        }
        doc.scroll_y = doc.scroll_y.clamp(0.0, max_y); doc.scroll_x = doc.scroll_x.clamp(0.0, max_x);
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.bg);
    let font = FontId::monospace(FONT);
    let first = (doc.scroll_y / ROW_H as f64).floor() as usize;
    let y_off = (doc.scroll_y - first as f64 * ROW_H as f64) as f32;
    let nvis = (body.height() / ROW_H).ceil() as usize + 2;
    let last = (first + nvis).min(nrows);
    // visible columns (scrolled part, then frozen)
    let fz = doc.frozen().min(ncols);
    let mut vis: Vec<usize> = Vec::new();
    for j in fz..ncols {
        let x = col_x(doc, &lay, j, &offs);
        if x + doc.col_width(j) < body.left() + frozen_w { continue }
        if x > body.right() { break }
        vis.push(j);
    }
    vis.extend(0..fz);
    let body_painter = ui.painter_at(body);
    let (cur, sel) = (doc.cursor(), doc.selection());
    let mut cells = 0usize;
    let hdr_painter = ui.painter_at(Rect::from_min_max(Pos2::new(body.left(), rect.top()), Pos2::new(body.right(), body.top())));
    let numeric: std::collections::HashMap<usize, bool> = vis.iter().map(|&j| (j, doc.is_numeric_col(j))).collect();
    let pills: std::collections::HashMap<usize, bool> = vis.iter().map(|&j| (j, doc.is_label_col(j)) /* T52: only columns the user marked */).collect();
    let mut pass = |painter: &egui::Painter, frozen_pass: bool, doc: &Doc| {
        for &j in vis.iter().filter(|&&j| (j < fz) == frozen_pass) {
            let x = col_x(doc, &lay, j, &offs);
            let w = doc.col_width(j);
            if frozen_pass { painter.rect_filled(Rect::from_min_max(Pos2::new(x, body.top()), Pos2::new(x + w, body.bottom())), 0.0, p.bg); }
            let maxc = max_chars(w, char_w);
            for i in first..last {
                let y = body.top() + (i - first) as f32 * ROW_H - y_off;
                let cell = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, ROW_H));
                if i == cur.0 { painter.rect_filled(cell, 0.0, p.accent_bg); } // redesign: the cursor row is tinted, no zebra
                if i >= sel.0.0 && i <= sel.1.0 && j >= sel.0.1 && j <= sel.1.1 { painter.rect_filled(cell, 0.0, p.sel_fill); }
                let t = doc.cell_preview(i, j, maxc);
                cells += 1;
                if !t.is_empty() {
                    // numbers line up on the right (design/pass-1.md item 3)
                    if pills.get(&j).copied().unwrap_or(false) {
                        // labelled pill (mockup: 12 px text, 4 px radius, 1 px x 8 px padding): the word carries the meaning, the fill only groups
                        let g = painter.layout_no_wrap(t, FontId::proportional(12.0), p.text);
                        let pw = (g.size().x + 16.0).min(w - 2.0 * CELL_PAD);
                        let pr = Rect::from_min_size(Pos2::new(x + CELL_PAD, y + (ROW_H - 20.0) / 2.0), Vec2::new(pw, 20.0));
                        painter.rect_filled(pr, 4.0, p.chip_bg);
                        painter.with_clip_rect(pr.intersect(painter.clip_rect())).galley(Pos2::new(pr.left() + 8.0, pr.center().y - g.size().y / 2.0), g, p.text);
                    }
                    else if numeric.get(&j).copied().unwrap_or(false) { painter.text(Pos2::new(x + w - CELL_PAD, y + (ROW_H - FONT) / 2.0 - 1.0), Align2::RIGHT_TOP, t, font.clone(), p.text); }
                    else { painter.text(Pos2::new(x + CELL_PAD, y + (ROW_H - FONT) / 2.0 - 1.0), Align2::LEFT_TOP, t, font.clone(), p.text); }
                }
            }
        }
    };
    pass(&body_painter, false, doc);
    pass(&body_painter, true, doc);
    out.frame_cells = cells;
    // horizontal grid lines + frozen divider
    for i in first..=last {
        let y = body.top() + (i - first) as f32 * ROW_H - y_off;
        body_painter.line_segment([Pos2::new(body.left(), y), Pos2::new(body.right(), y)], Stroke::new(1.0, p.grid));
    }
    if fz > 0 { let x = body.left() + frozen_w; body_painter.line_segment([Pos2::new(x, body.top()), Pos2::new(x, body.bottom())], Stroke::new(2.0, p.accent.gamma_multiply(0.6))); }
    // cursor
    if nrows > 0 && ncols > 0 && cur.0 >= first && cur.0 < last && vis.contains(&cur.1) {
        let x = col_x(doc, &lay, cur.1, &offs); let y = body.top() + (cur.0 - first) as f32 * ROW_H - y_off;
        body_painter.rect_stroke(Rect::from_min_size(Pos2::new(x, y), Vec2::new(doc.col_width(cur.1), ROW_H)), 0.0, Stroke::new(2.0, p.cursor), StrokeKind::Inside);
    }

    // bad rows (redesign): the number goes to the error colour (gutter below) and a named bad field gets a wavy underline in error_line
    let marks = doc.error_marks(first, last);
    for &(i, f) in &marks {
        let Some(j) = f.filter(|j| vis.contains(j)) else { continue };
        let x = col_x(doc, &lay, j, &offs); let w = doc.col_width(j);
        let y = body.top() + (i - first) as f32 * ROW_H - y_off + (ROW_H + FONT) / 2.0 + 1.0;
        // under the value only (mockup: text-decoration on the value); an empty bad field keeps a short mark
        let pill = pills.get(&j).copied().unwrap_or(false);
        let t = doc.cell_preview(i, j, max_chars(w, char_w));
        let tw = if t.is_empty() { 12.0 } else { body_painter.layout_no_wrap(t, if pill { FontId::proportional(12.0) } else { font.clone() }, p.text).size().x };
        let (x0, x1) = if numeric.get(&j).copied().unwrap_or(false) && !pill { let r = x + w - CELL_PAD; ((r - tw).max(x + CELL_PAD), r) } else { wavy_span(x, w, tw, pill) };
        let pts: Vec<Pos2> = (0..=((x1 - x0) / 3.0).max(1.0) as usize).map(|k| Pos2::new(x0 + k as f32 * 3.0, y + if k % 2 == 0 { 0.0 } else { 2.0 })).collect();
        body_painter.add(egui::Shape::line(pts, Stroke::new(1.0, p.error_line)));
    }
    // ---- gutter ----
    let gp = ui.painter_at(Rect::from_min_max(Pos2::new(rect.left(), body.top()), Pos2::new(body.left(), body.bottom())));
    gp.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), body.top()), Pos2::new(body.left(), body.bottom())), 0.0, p.gutter_bg);
    for i in first..last {
        let y = body.top() + (i - first) as f32 * ROW_H - y_off;
        let active = i >= sel.0.0 && i <= sel.1.0;
        gp.text(Pos2::new(body.left() - 8.0, y + (ROW_H - FONT) / 2.0 - 1.0), Align2::RIGHT_TOP, (doc.trow(i) + 1 - doc.table().header_rows()).to_string(), font.clone(), if marks.iter().any(|m| m.0 == i) { p.error } else if active { p.accent } else { p.dim });
    }
    // gutter click: select row
    let gutter_rect = Rect::from_min_max(Pos2::new(rect.left(), body.top()), Pos2::new(body.left(), body.bottom()));
    let gr = ui.interact(gutter_rect, ui.id().with("gutter"), Sense::click_and_drag());
    if gr.clicked() || gr.dragged() {
        if let Some(pos) = gr.interact_pointer_pos() {
            let i = (((pos.y - body.top() + y_off) / ROW_H).floor().max(0.0) as usize + first).min(nrows.saturating_sub(1));
            let ext = gr.dragged() || ui.input(|i| i.modifiers.shift);
            if ext { doc.goto(i, ncols.saturating_sub(1), true) } else { doc.goto(i, 0, false); doc.goto(i, ncols.saturating_sub(1), true) }
        }
    }

    // ---- header ----
    let hr = Rect::from_min_max(Pos2::new(rect.left(), rect.top()), Pos2::new(body.right(), body.top()));
    let hp = ui.painter_at(hr);
    hp.rect_filled(hr, 0.0, p.header_bg);
    hp.rect_filled(Rect::from_min_max(hr.min, Pos2::new(body.left(), hr.bottom())), 0.0, p.gutter_bg);
    let mut hdr_pass = |frozen_pass: bool, ui: &mut egui::Ui, doc: &mut Doc, out: &mut GridOut| {
        for &j in vis.iter().filter(|&&j| (j < fz) == frozen_pass) {
            let x = col_x(doc, &lay, j, &offs);
            let w = doc.col_width(j);
            let cell = Rect::from_min_size(Pos2::new(x, htop), Vec2::new(w, HEADER_H));
            let pp = if frozen_pass { &hp } else { &hdr_painter };
            pp.rect_filled(cell, 0.0, p.header_bg);
            let active = j >= sel.0.1 && j <= sel.1.1;
            let maxc = (((w - 22.0) / char_w) as usize).max(1);
            let _ = maxc;
            let blank = doc.header(j).is_empty();
            let name = ellipsize(ui.ctx(), &doc.header_label(j), 13.0, w - 14.0);
            // two lines (design/pass-1.md item 3): the name, then its type in small dim text; a numeric column is right-aligned like its cells
            let right = doc.is_numeric_col(j);
            let ax = if right { x + w - CELL_PAD } else { x + CELL_PAD };
            let anchor = if right { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
            pp.text(Pos2::new(ax, htop + 4.0), anchor, name, FontId::proportional(13.0), if active { p.accent } else if blank { p.dim } else { p.header_text });
            let ty = if doc.is_indexing() { format!("{}?", doc.type_label(j)) } else { doc.type_label(j) };
            if w >= 48.0 { pp.text(Pos2::new(ax, htop + 21.0), anchor, ty, FontId::proportional(11.0), p.dim); }
            pp.line_segment([Pos2::new(x + w, htop), Pos2::new(x + w, hr.bottom())], Stroke::new(1.0, p.grid));
            let clip = if frozen_pass { hr } else { Rect::from_min_max(Pos2::new(body.left() + frozen_w, hr.top()), hr.max) };
            let vis_cell = cell.intersect(clip);
            if vis_cell.width() < 4.0 { continue }
            let hresp = ui.interact(Rect::from_min_max(vis_cell.min, Pos2::new((vis_cell.max.x - 5.0).max(vis_cell.min.x + 1.0), vis_cell.max.y)), ui.id().with(("h", j)), Sense::click_and_drag());
            if hresp.double_clicked() { let _ = doc.begin_edit_header(j); }
            else if hresp.clicked() { doc.select_col(j) }
            hresp.context_menu(|ui| header_menu(ui, doc, j, out));
            let rr = ui.interact(Rect::from_min_max(Pos2::new((cell.right() - 5.0).max(vis_cell.left()), cell.top()), Pos2::new(cell.right() + 3.0, cell.bottom())).intersect(clip.expand2(Vec2::new(3.0, 0.0))), ui.id().with(("r", j)), Sense::drag());
            if rr.hovered() || rr.dragged() { ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal) }
            if rr.dragged() { let nw = doc.col_width(j) + rr.drag_delta().x; doc.set_col_width(j, nw) }
            if rr.double_clicked() { doc.set_col_width(j, crate::model::DEFAULT_COL_W) }
        }
    };
    hdr_pass(false, ui, doc, out);
    hdr_pass(true, ui, doc, out);
    if gband > 0.0 {
        let fz_n = doc.frozen().min(ncols);
        for s in doc.group_spans() {
            // a run that crosses the frozen boundary is drawn as two pieces
            for (j0, j1, frozen_piece) in [(s.j0, s.j1.min(fz_n.saturating_sub(1)), true), (s.j0.max(fz_n), s.j1, false)] {
                if j0 > j1 || (frozen_piece && fz_n == 0) { continue }
                let (x0, x1) = (col_x(doc, &lay, j0, &offs), col_x(doc, &lay, j1, &offs) + doc.col_width(j1));
                let clip = if frozen_piece { hr } else { Rect::from_min_max(Pos2::new(body.left() + frozen_w, hr.top()), hr.max) };
                let cell = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.top() + GROUP_H)).intersect(clip);
                if cell.width() < 2.0 { continue }
                let pp = hp.with_clip_rect(clip.intersect(hp.clip_rect()));
                pp.rect_filled(cell.shrink2(Vec2::new(1.0, 1.0)), 3.0, p.bg_raised);
                let label = format!("{} {}", if s.collapsed { ">" } else { "v" }, if s.collapsed { String::new() } else { s.name.clone() });
                pp.text(Pos2::new(cell.left() + 6.0, rect.top() + (GROUP_H - FONT) / 2.0 - 1.0), Align2::LEFT_TOP, label, FontId::monospace(FONT - 2.0), p.accent);
                let id = ui.id().with(("grp", s.group, j0));
                let r = ui.interact(cell, id, Sense::click());
                if r.clicked() { doc.toggle_group(s.group) }
                r.on_hover_text(format!("{} ({})", s.name, if s.collapsed { crate::i18n::t("grp.expand") } else { crate::i18n::t("grp.collapse") })).context_menu(|ui| {
                    if ui.button(crate::i18n::t("grp.ungroup")).clicked() { doc.ungroup(s.group); ui.close() }
                });
            }
        }
    }
    hp.line_segment([Pos2::new(rect.left(), hr.bottom()), Pos2::new(rect.right(), hr.bottom())], Stroke::new(1.5, p.grid));
    hp.text(Pos2::new(rect.left() + 8.0, rect.top() + (HEADER_H - FONT) / 2.0 - 1.0), Align2::LEFT_TOP, "#", font.clone(), p.dim);

    // ---- body interaction ----
    if ncols > 0 && nrows > 0 {
        let hit = |pos: Pos2, doc: &Doc| -> (usize, usize) {
            let i = (((pos.y - body.top() + y_off) / ROW_H).floor().max(0.0) as usize + first).min(nrows - 1);
            let jj = if pos.x < body.left() + frozen_w {
                (0..fz).find(|&j| pos.x < col_x(doc, &lay, j, &offs) + doc.col_width(j)).unwrap_or(fz.saturating_sub(1))
            } else {
                (fz..ncols).find(|&j| pos.x < col_x(doc, &lay, j, &offs) + doc.col_width(j)).unwrap_or(ncols - 1)
            };
            (i, jj)
        };
        if resp.double_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() { let (i, j) = hit(pos, doc); doc.goto(i, j, false); let _ = doc.begin_edit(None); }
        } else if resp.clicked() || resp.drag_started() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (i, j) = hit(pos, doc);
                let ext = resp.dragged() && !resp.drag_started() || ui.input(|x| x.modifiers.shift);
                if !doc.is_editing() { doc.goto(i, j, ext) }
                if resp.dragged() {
                    // edge auto-scroll
                    if pos.y > body.bottom() - 6.0 { doc.scroll_y += 10.0 } else if pos.y < body.top() + 6.0 { doc.scroll_y -= 10.0 }
                    ui.ctx().request_repaint();
                }
            }
        }
        if resp.secondary_clicked() { if let Some(pos) = resp.interact_pointer_pos() { let (i, j) = hit(pos, doc); if !doc.in_selection(i, j) { doc.goto(i, j, false) } } }
        resp.context_menu(|ui| cell_menu(ui, out));
    }

    // ---- scrollbars ----
    let vt = Rect::from_min_max(Pos2::new(body.right(), body.top()), Pos2::new(rect.right(), body.bottom()));
    let thumb_h = if content_h > 0.0 { ((body.height() as f64 / content_h) as f32 * vt.height()).clamp(24.0, vt.height()) } else { vt.height() };
    let thumb_y = if max_y > 0.0 { vt.top() + (doc.scroll_y / max_y) as f32 * (vt.height() - thumb_h) } else { vt.top() };
    ui.painter().rect_filled(vt, 0.0, p.gutter_bg);
    let vr = ui.interact(vt, ui.id().with("vbar"), Sense::click_and_drag());
    if (vr.dragged() || vr.clicked()) && max_y > 0.0 {
        if let Some(pos) = vr.interact_pointer_pos() { let f = ((pos.y - vt.top() - thumb_h / 2.0) / (vt.height() - thumb_h)).clamp(0.0, 1.0); doc.scroll_y = f as f64 * max_y; }
    }
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(vt.left() + 2.0, thumb_y), Vec2::new(vt.width() - 4.0, thumb_h)), 4.0, if vr.hovered() || vr.dragged() { p.accent } else { p.dim.gamma_multiply(0.6) });
    let ht = Rect::from_min_max(Pos2::new(body.left(), body.bottom()), Pos2::new(body.right(), rect.bottom()));
    ui.painter().rect_filled(ht, 0.0, p.gutter_bg);
    if max_x > 0.0 {
        let tw = ((body.width() / total_w) * ht.width()).clamp(24.0, ht.width());
        let tx = ht.left() + (doc.scroll_x / max_x) * (ht.width() - tw);
        let hr2 = ui.interact(ht, ui.id().with("hbar"), Sense::click_and_drag());
        if hr2.dragged() || hr2.clicked() { if let Some(pos) = hr2.interact_pointer_pos() { let f = ((pos.x - ht.left() - tw / 2.0) / (ht.width() - tw)).clamp(0.0, 1.0); doc.scroll_x = f * max_x; } }
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(tx, ht.top() + 2.0), Vec2::new(tw, ht.height() - 4.0)), 4.0, if hr2.hovered() || hr2.dragged() { p.accent } else { p.dim.gamma_multiply(0.6) });
    }

    // ---- editor overlay ----
    if let Some((header, row, col)) = doc.edit_target() {
        let x = col_x(doc, &lay, col, &offs);
        let y = if header { htop } else { body.top() + (row as f32 - first as f32) * ROW_H - y_off };
        let in_view = header || (row >= first && row < last);
        if in_view {
            // T55: a numeric cell is right-aligned, so its (wider) editor shares the cell's right edge and right-aligns its text
            let (cw, w) = (doc.col_width(col), doc.col_width(col).max(180.0));
            let right = !header && doc.is_numeric_col(col);
            edit_overlay(ui, doc, p, Pos2::new(if right { x + cw - w } else { x }, y), w, header, right, out);
        } else { doc.reveal = true; }
    }
}

fn preview_str(s: &str, maxc: usize) -> String {
    if s.chars().count() <= maxc { s.to_string() } else { let mut t: String = s.chars().take(maxc.saturating_sub(1)).collect(); t.push('\u{2026}'); t }
}

fn header_menu(ui: &mut egui::Ui, doc: &mut Doc, j: usize, out: &mut GridOut) {
    if ui.button(crate::i18n::t("hm.sort_asc")).clicked() { out.header_menu_sort = Some((j, false)); ui.close() }
    if ui.button(crate::i18n::t("hm.sort_desc")).clicked() { out.header_menu_sort = Some((j, true)); ui.close() }
    if ui.button(crate::i18n::t("hm.sort_num")).clicked() { let _ = doc.sort(j, SortKind::Numeric, false); ui.close() }
    if ui.button(crate::i18n::t("hm.sort_nat")).clicked() { let _ = doc.sort(j, SortKind::Natural, false); ui.close() }
    ui.separator();
    if ui.button(crate::i18n::t("hm.freeze")).clicked() { doc.set_frozen(j + 1); ui.close() }
    if ui.button(crate::i18n::t("hm.unfreeze")).clicked() { doc.set_frozen(0); ui.close() }
    if ui.button(crate::i18n::t("hm.hide")).clicked() { doc.hide_col(j); ui.close() }
    let mut labels = doc.is_label_col(j);
    if ui.checkbox(&mut labels, crate::i18n::t("hm.labels")).on_hover_text(crate::i18n::t("hm.labels_tip")).changed() { doc.toggle_label_col(j); ui.close() }
    if doc.hidden_count() > 0 && ui.button(crate::i18n::tn("hm.show", doc.hidden_count())).clicked() { doc.show_all_cols(); ui.close() }
    if ui.button(crate::i18n::t("hm.left")).clicked() && j > 0 { doc.move_col_view(j, j - 1); ui.close() }
    if ui.button(crate::i18n::t("hm.right")).clicked() && j + 1 < doc.ncols() { doc.move_col_view(j, j + 1); ui.close() }
    ui.separator();
    if let Some(gi) = doc.group_at(j) { if ui.button(crate::i18n::t("grp.ungroup")).clicked() { doc.ungroup(gi); ui.close() } }
    let id = ui.id().with("grp_name");
    let mut name: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text(crate::i18n::t("grp.name")).desired_width(110.0));
        let go = ui.button(crate::i18n::t("grp.make")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if go && !name.trim().is_empty() { let (a, b) = doc.selection(); if j < a.1 || j > b.1 { doc.select_col(j) } doc.group_selection(name.trim()); name.clear(); ui.close() }
    });
    ui.data_mut(|d| d.insert_temp(id, name));
    ui.separator();
    if ui.button(crate::i18n::t("hm.rename")).clicked() { let _ = doc.begin_edit_header(j); ui.close() }
}

fn cell_menu(ui: &mut egui::Ui, out: &mut GridOut) {
    use crate::keymap::Action::*;
    for (label, a) in [("Copy", Copy), ("Cut", Cut), ("Paste", Paste), ("Clear", Delete), ("Insert row above", InsertRowAbove), ("Insert row below", InsertRowBelow),
        ("Duplicate row", DuplicateRow), ("Delete row(s)", DeleteRow), ("Insert column right", InsertColRight), ("Delete column", DeleteCol)] {
        if ui.button(label).clicked() { out.cell_menu = Some(a); ui.close() }
    }
}

fn edit_overlay(ui: &mut egui::Ui, doc: &mut Doc, p: &Palette, pos: Pos2, w: f32, header: bool, align_right: bool, out: &mut GridOut) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::new("cell_editor");
    let mut text = doc.edit_text().unwrap_or("").to_string();
    let lines = text.matches('\n').count() + 1;
    // Completion (design/grid.md §4): proposals only; applied by Tab / Right at end / Enter on an arrow-highlighted item / click.
    if !header && doc.cmp.is_none() {
        if let Some((_, _, col)) = doc.edit_target() { doc.cmp = Some(Completion::new(doc.column_completion_source(col))); doc.cmp_nav = false }
    }
    if let Some(c) = doc.cmp.as_mut() { if c.poll() { ctx.request_repaint() } else if c.is_pending() { ctx.request_repaint_after(std::time::Duration::from_millis(8)) } }
    let popup_open = doc.cmp.as_ref().is_some_and(|c| !c.items().is_empty());
    // Enter commits, Tab commits and moves right, Escape cancels (closes the popup first), Shift/Alt+Enter inserts a newline.
    let at_end = text_cursor_at_end(&ctx, id, &text); // before input_mut: both lock the context
    let (nl, enter, tab, esc, down, up, right) = ctx.input_mut(|i| {
        // newline first: consume_key(NONE, Enter) would otherwise also match Shift+Enter
        let nl = i.consume_key(Modifiers::SHIFT, Key::Enter) || i.consume_key(Modifiers::ALT, Key::Enter);
        let (down, up) = if popup_open { (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp)) } else { (false, false) };
        let right = popup_open && at_end && i.consume_key(Modifiers::NONE, Key::ArrowRight);
        (nl, i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape), down, up, right)
    });
    if let Some(c) = doc.cmp.as_mut() {
        if down { c.next(); doc.cmp_nav = true }
        if up { c.prev(); doc.cmp_nav = true }
    }
    let accept = |doc: &mut Doc, text: &mut String| -> bool {
        let Some(e) = doc.cmp.as_mut().and_then(|c| c.accept()) else { return false };
        *text = e.apply(text);
        let idx = text[..e.start + e.text.len()].chars().count();
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx))));
        st.store(&ctx, id);
        doc.set_edit_text(text.clone());
        doc.cmp_nav = false;
        true
    };
    let (mut enter, mut tab, mut esc) = (enter, tab, esc);
    if popup_open {
        if tab || right { if accept(doc, &mut text) { tab = false } }
        else if enter && doc.cmp_nav { accept(doc, &mut text); }
        if esc { if let Some(c) = doc.cmp.as_mut() { c.dismiss() } esc = false; enter = false }
    }
    if nl {
        let mut idx = text.chars().count();
        if let Some(st) = egui::TextEdit::load_state(&ctx, id) { if let Some(r) = st.cursor.char_range() { idx = usize::from(r.primary.index).min(idx) } }
        let byte = text.char_indices().nth(idx).map_or(text.len(), |(b, _)| b);
        text.insert(byte, '\n');
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx + 1))));
        st.store(&ctx, id);
        doc.set_edit_text(text.clone());
    }
    let h = (ROW_H * lines.min(8) as f32).max(ROW_H);
    let mut clicked: Option<usize> = None;
    egui::Area::new(id.with("area")).order(egui::Order::Foreground).fixed_pos(pos).show(&ctx, |ui| {
        egui::Frame::NONE.fill(p.bg).stroke(Stroke::new(2.0, p.cursor)).show(ui, |ui| {
            // T55: left-aligned text starts 12 px in, like the cell (minus the 2 px frame); a numeric cell's text ends
            // 12 px from the right edge, so its left margin is what the text leaves (simpler than TextEdit's align, whose box hugs the text)
            let left = if align_right {
                let tw = ui.painter().layout_no_wrap(text.clone(), FontId::monospace(FONT), p.text).size().x;
                (w - 2.0 - CELL_PAD - tw).round().clamp(CELL_PAD - 2.0, 127.0)
            } else { CELL_PAD - 2.0 };
            let te = egui::TextEdit::multiline(&mut text).id(id).font(FontId::monospace(FONT)).desired_width(w - 4.0).desired_rows(1).frame(egui::Frame::NONE.inner_margin(egui::Margin { left: left as i8, right: 4, top: ((ROW_H - FONT) / 2.0 - 2.5) as i8, bottom: 3 })) /* T55: text where the cell drew it: 12 px pad minus the 2 px frame; .margin() is ignored with a custom frame */.min_size(Vec2::new(w - 4.0, h - 4.0));
            let out = te.show(ui);
            let r = &out.response;
            // T53: the editor is named after its column (screen readers, kittest's check)
            let name = crate::i18n::tf("cell.edit", &[("col", doc.header_label(doc.cursor().1))]);
            ctx.accesskit_node_builder(r.id, |n| n.set_label(name));
            if !r.has_focus() && !r.lost_focus() { r.request_focus() }
            if r.changed() { doc.set_edit_text(text.clone()); doc.cmp_nav = false }
            if !header && text != doc.cmp_last {
                doc.cmp_last = text.clone();
                let cur = out.cursor_range.map_or(text.chars().count(), |c| usize::from(c.primary.index));
                let byte = text.char_indices().nth(cur).map_or(text.len(), |(b, _)| b);
                let col = doc.edit_target().map(|t| t.2);
                if let Some(c) = doc.cmp.as_mut() {
                    if text.is_empty() || text.contains('\n') { c.dismiss() } else { c.request(&text, byte, col) }
                }
            }
            // ghost text: the rest of the selected item, dim, right after the caret (end of a single-line text only)
            if let Some(g) = doc.cmp.as_ref().and_then(|c| c.ghost()) {
                if out.cursor_range.is_some_and(|c| usize::from(c.primary.index) >= text.chars().count()) && !text.contains('\n') {
                    let end = out.galley_pos + out.galley.pos_from_cursor(out.galley.end()).right_top().to_vec2();
                    ui.painter().text(end, egui::Align2::LEFT_TOP, g, FontId::monospace(FONT), p.dim);
                }
            }
        });
    });
    if let Some(c) = doc.cmp.as_ref().filter(|c| !c.items().is_empty()) {
        let sel = c.selected();
        egui::Area::new(id.with("cmp")).order(egui::Order::Tooltip).fixed_pos(pos + Vec2::new(0.0, h + 2.0)).show(&ctx, |ui| {
            egui::Frame::NONE.fill(p.bg).stroke(Stroke::new(1.0, p.dim)).inner_margin(2.0).show(ui, |ui| {
                let widths: Vec<f32> = c.items().iter().map(|it| {
                    let a = ui.painter().layout_no_wrap(it.label.clone(), FontId::monospace(FONT), p.text).size().x;
                    let b = if it.detail.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(it.detail.clone(), FontId::proportional(FONT * 0.8), p.dim).size().x + 24.0 };
                    a + b + 16.0
                }).collect();
                ui.set_width(popup_width(&widths, ctx.content_rect().width()));
                for (i, it) in c.items().iter().enumerate() {
                    let row = ui.horizontal(|ui| {
                        let l = ui.selectable_label(i == sel, RichText::new(&it.label).monospace());
                        if !it.detail.is_empty() { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.label(RichText::new(&it.detail).color(p.dim).small()); }); }
                        l
                    });
                    if row.inner.clicked() { clicked = Some(i) }
                }
            });
        });
    }
    if let Some(i) = clicked { if let Some(c) = doc.cmp.as_mut() { let ins = c.items()[i].insert.clone(); c.select_by_insert(&ins) } accept(doc, &mut text); }
    let _ = header;
    if esc { doc.cancel_edit(); out.edit_ended = true }
    else if enter || tab {
        doc.set_edit_text(text);
        if let Err(e) = doc.commit_edit() { doc.set_status(e.text()) }
        out.edit_ended = true;
        if header { return }
        if tab { doc.move_cursor(0, 1, false) } else { doc.move_cursor(1, 0, false) }
        doc.reveal = true;
    }
}

fn text_cursor_at_end(ctx: &egui::Context, id: egui::Id, text: &str) -> bool {
    egui::TextEdit::load_state(ctx, id).and_then(|st| st.cursor.char_range()).is_none_or(|r| usize::from(r.primary.index) >= text.chars().count() && usize::from(r.secondary.index) >= text.chars().count())
}

pub fn auto_scroll() -> Option<f64> {
    static V: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("QUOIN_AUTOSCROLL").ok().and_then(|s| s.parse().ok()))
}
#[allow(dead_code)]
fn _unused(_: Color32) {}

/// `text` cut with an ellipsis so that it is at most `max_w` wide in the proportional font of `size` (header names are not monospace).
pub(crate) fn ellipsize(ctx: &egui::Context, text: &str, size: f32, max_w: f32) -> String {
    let width = |s: &str| ctx.fonts_mut(|f| f.layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::PLACEHOLDER).size().x);
    if width(text) <= max_w { return text.to_string() }
    let chars: Vec<char> = text.chars().collect();
    for n in (1..chars.len()).rev() { let s: String = chars[..n].iter().collect::<String>() + "\u{2026}"; if width(&s) <= max_w { return s } }
    "\u{2026}".to_string()
}
