//! Vector line icons in a Fluent-like style, drawn with the painter so they are
//! crisp at every DPI. Also the shared theme and button widgets.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    ChevronLeft,
    ChevronRight,
    ZoomIn,
    ZoomOut,
    Fit,
    Actual,
    RotateCw,
    RotateCcw,
    Annotate,
    Resize,
    Save,
    More,
    Close,
    Minimize,
    Maximize,
    Restore,
    Fullscreen,
    Folder,
    Image,
    Project,
    Batch,
    Settings,
    Grid,
    Info,
    Undo,
    Redo,
    Delete,
    Select,
    Text,
    Callout,
    Pen,
    Highlighter,
    Line,
    Arrow,
    DoubleArrow,
    Rect,
    Ellipse,
    Shapes,
    Marker,
    Point,
    Highlight,
    Spotlight,
    Blur,
    Pixelate,
    Eye,
    EyeOff,
    Layers,
    Up,
    Down,
    Duplicate,
    Group,
    Ungroup,
    Star,
    Check,
    Plus,
    Export,
    Pin,
    NewWindow,
    Crop,
    Viewer,
    Camera,
    Monitor,
    Eyedropper,
    CloneStamp,
    Patch,
    /// SLR shutter / iris: six blades around the opening.
    Shutter,
    Vignette,
    Magnifier,
    Printer,
}

pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 20.0;
    let o = rect.center() - vec2(10.0 * s, 10.0 * s);
    let pt = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * s, o.y + y * s) };
    let w = (1.5 * s).max(1.0);
    let st = Stroke::new(w, color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    };
    let filled = |pts: &[(f32, f32)], c: Color32| {
        p.add(Shape::convex_polygon(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), c, Stroke::NONE));
    };
    let circle = |x: f32, y: f32, r: f32| {
        p.circle_stroke(pt(x, y), r * s, st);
    };
    let dot = |x: f32, y: f32, r: f32| {
        p.circle_filled(pt(x, y), r * s, color);
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| -> Vec<Pos2> {
        let n = 24;
        (0..=n)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                pt(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    let rrect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(pt(x0, y0), pt(x1, y1)), CornerRadius::same((r * s) as u8), st, StrokeKind::Middle);
    };
    let soft = color.gamma_multiply(0.35);
    match icon {
        Icon::ChevronLeft => line(&[(12.5, 4.0), (6.5, 10.0), (12.5, 16.0)]),
        Icon::ChevronRight => line(&[(7.5, 4.0), (13.5, 10.0), (7.5, 16.0)]),
        Icon::ZoomIn | Icon::ZoomOut => {
            circle(8.5, 8.5, 5.5);
            line(&[(12.6, 12.6), (17.0, 17.0)]);
            line(&[(6.0, 8.5), (11.0, 8.5)]);
            if icon == Icon::ZoomIn {
                line(&[(8.5, 6.0), (8.5, 11.0)]);
            }
        }
        Icon::Fit => {
            rrect(2.5, 4.5, 17.5, 15.5, 2.0);
            line(&[(5.5, 9.0), (5.5, 7.5), (7.5, 7.5)]);
            line(&[(12.5, 7.5), (14.5, 7.5), (14.5, 9.0)]);
            line(&[(14.5, 11.0), (14.5, 12.5), (12.5, 12.5)]);
            line(&[(7.5, 12.5), (5.5, 12.5), (5.5, 11.0)]);
        }
        Icon::Actual => {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "1:1", egui::FontId::proportional(9.5 * s), color);
        }
        Icon::RotateCw | Icon::RotateCcw => {
            let mut pts = arc(10.0, 10.5, 6.0, -230.0, 20.0);
            if icon == Icon::RotateCcw {
                for q in pts.iter_mut() {
                    q.x = rect.center().x * 2.0 - q.x;
                }
            }
            let end = *pts.last().unwrap();
            p.add(Shape::line(pts, st));
            let dir = if icon == Icon::RotateCw { 1.0 } else { -1.0 };
            p.add(Shape::line(vec![end + vec2(-3.5 * s * dir, -0.5 * s), end, end + vec2(0.5 * s * dir, -3.6 * s)], st));
        }
        Icon::Annotate | Icon::Pen => {
            closed(&[(13.0, 3.5), (16.5, 7.0), (7.5, 16.0), (3.5, 16.5), (4.0, 12.5)]);
            line(&[(11.0, 5.5), (14.5, 9.0)]);
        }
        Icon::Resize => {
            rrect(2.5, 9.0, 11.0, 17.5, 1.5);
            line(&[(9.0, 11.0), (17.0, 3.0)]);
            line(&[(12.0, 3.0), (17.0, 3.0), (17.0, 8.0)]);
        }
        Icon::Save => {
            closed(&[(3.0, 3.0), (14.0, 3.0), (17.0, 6.0), (17.0, 17.0), (3.0, 17.0)]);
            line(&[(6.5, 3.0), (6.5, 7.0), (12.5, 7.0), (12.5, 3.0)]);
            rrect(6.0, 11.0, 14.0, 17.0, 0.5);
        }
        Icon::More => {
            dot(4.5, 10.0, 1.5);
            dot(10.0, 10.0, 1.5);
            dot(15.5, 10.0, 1.5);
        }
        Icon::Close => {
            line(&[(5.0, 5.0), (15.0, 15.0)]);
            line(&[(15.0, 5.0), (5.0, 15.0)]);
        }
        Icon::Minimize => line(&[(5.0, 10.0), (15.0, 10.0)]),
        Icon::Maximize => rrect(5.0, 5.0, 15.0, 15.0, 1.0),
        Icon::Restore => {
            rrect(4.5, 7.0, 13.0, 15.5, 1.0);
            line(&[(7.0, 7.0), (7.0, 4.5), (15.5, 4.5), (15.5, 13.0), (13.0, 13.0)]);
        }
        Icon::Fullscreen => {
            line(&[(3.0, 7.5), (3.0, 3.0), (7.5, 3.0)]);
            line(&[(12.5, 3.0), (17.0, 3.0), (17.0, 7.5)]);
            line(&[(17.0, 12.5), (17.0, 17.0), (12.5, 17.0)]);
            line(&[(7.5, 17.0), (3.0, 17.0), (3.0, 12.5)]);
        }
        Icon::Folder => closed(&[(2.5, 5.0), (8.0, 5.0), (9.5, 7.0), (17.5, 7.0), (17.5, 16.0), (2.5, 16.0)]),
        Icon::Image => {
            rrect(2.5, 4.0, 17.5, 16.0, 2.0);
            line(&[(4.0, 14.5), (8.0, 10.0), (11.0, 13.0), (13.0, 11.0), (16.0, 14.5)]);
            circle(13.5, 7.5, 1.3);
        }
        Icon::Project => {
            closed(&[(5.0, 2.5), (12.0, 2.5), (15.5, 6.0), (15.5, 17.5), (5.0, 17.5)]);
            line(&[(12.0, 2.5), (12.0, 6.0), (15.5, 6.0)]);
            line(&[(7.5, 14.5), (10.0, 11.0), (11.5, 12.5), (13.0, 11.0)]);
            dot(8.5, 8.5, 1.0);
        }
        Icon::Batch => {
            rrect(5.5, 2.5, 17.5, 12.5, 1.5);
            line(&[(3.5, 5.5), (3.5, 15.0), (14.5, 15.0)]);
            line(&[(1.5, 8.0), (1.5, 17.5), (12.0, 17.5)]);
        }
        Icon::Settings => {
            circle(10.0, 10.0, 2.6);
            circle(10.0, 10.0, 5.8);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                line(&[(10.0 + 5.8 * a.cos(), 10.0 + 5.8 * a.sin()), (10.0 + 8.0 * a.cos(), 10.0 + 8.0 * a.sin())]);
            }
        }
        Icon::Grid => {
            rrect(3.0, 3.0, 9.0, 9.0, 1.0);
            rrect(11.0, 3.0, 17.0, 9.0, 1.0);
            rrect(3.0, 11.0, 9.0, 17.0, 1.0);
            rrect(11.0, 11.0, 17.0, 17.0, 1.0);
        }
        Icon::Info => {
            circle(10.0, 10.0, 7.5);
            dot(10.0, 6.5, 1.0);
            line(&[(10.0, 9.0), (10.0, 14.0)]);
        }
        Icon::Undo | Icon::Redo => {
            let mut pts: Vec<Pos2> = arc(11.0, 11.5, 5.0, -90.0, 90.0);
            pts.insert(0, pt(4.5, 6.5));
            pts.push(pt(7.0, 16.5));
            let mut head = vec![pt(7.5, 3.5), pt(4.5, 6.5), pt(7.5, 9.5)];
            if icon == Icon::Redo {
                for q in pts.iter_mut().chain(head.iter_mut()) {
                    q.x = rect.center().x * 2.0 - q.x;
                }
            }
            p.add(Shape::line(pts, st));
            p.add(Shape::line(head, st));
        }
        Icon::Delete => {
            line(&[(3.5, 5.5), (16.5, 5.5)]);
            line(&[(8.0, 5.5), (8.0, 3.5), (12.0, 3.5), (12.0, 5.5)]);
            line(&[(5.0, 5.5), (6.0, 17.0), (14.0, 17.0), (15.0, 5.5)]);
            line(&[(8.5, 8.5), (8.7, 14.0)]);
            line(&[(11.5, 8.5), (11.3, 14.0)]);
        }
        Icon::Select => closed(&[(5.0, 2.5), (5.0, 16.0), (8.5, 12.5), (11.0, 17.5), (13.0, 16.5), (10.5, 11.8), (15.0, 11.5)]),
        Icon::Text => {
            line(&[(4.5, 5.5), (4.5, 3.5), (15.5, 3.5), (15.5, 5.5)]);
            line(&[(10.0, 3.5), (10.0, 16.5)]);
            line(&[(7.5, 16.5), (12.5, 16.5)]);
        }
        Icon::Callout => {
            closed(&[(2.5, 3.5), (17.5, 3.5), (17.5, 13.0), (10.0, 13.0), (5.5, 17.0), (6.0, 13.0), (2.5, 13.0)]);
            line(&[(6.0, 7.0), (14.0, 7.0)]);
            line(&[(6.0, 9.8), (11.5, 9.8)]);
        }
        Icon::Highlighter => {
            closed(&[(12.0, 2.5), (16.5, 7.0), (10.0, 13.5), (6.0, 13.5), (5.5, 9.0)]);
            line(&[(6.0, 13.5), (4.0, 15.5)]);
            p.rect_filled(Rect::from_min_max(pt(2.0, 16.0), pt(18.0, 18.5)), 1.0, Color32::from_rgba_unmultiplied(255, 220, 0, 200));
        }
        Icon::Line => line(&[(4.0, 16.0), (16.0, 4.0)]),
        Icon::Arrow => {
            line(&[(4.0, 16.0), (15.5, 4.5)]);
            filled(&[(16.5, 3.5), (15.6, 9.6), (10.4, 4.4)], color);
        }
        Icon::DoubleArrow => {
            line(&[(5.0, 15.0), (15.0, 5.0)]);
            filled(&[(16.5, 3.5), (15.6, 9.6), (10.4, 4.4)], color);
            filled(&[(3.5, 16.5), (4.4, 10.4), (9.6, 15.6)], color);
        }
        Icon::Rect => rrect(3.0, 5.0, 17.0, 15.0, 0.5),
        Icon::Ellipse => {
            let pts: Vec<Pos2> = (0..40)
                .map(|i| {
                    let a = i as f32 / 40.0 * std::f32::consts::TAU;
                    pt(10.0 + 7.5 * a.cos(), 10.0 + 5.5 * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Shapes => {
            let pts: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { 8.0 } else { 3.4 };
                    let a = (-90.0 + i as f32 * 36.0f32).to_radians();
                    (10.0 + r * a.cos(), 10.8 + r * a.sin())
                })
                .collect();
            closed(&pts);
        }
        Icon::Marker => {
            p.circle_filled(pt(10.0, 10.0), 7.5 * s, color);
            p.text(pt(10.0, 10.2), egui::Align2::CENTER_CENTER, "1", egui::FontId::proportional(10.0 * s), Color32::from_gray(30));
        }
        Icon::Point => {
            p.circle_filled(pt(10.0, 10.0), 4.5 * s, color);
            circle(10.0, 10.0, 7.0);
        }
        Icon::Highlight => {
            p.rect_filled(Rect::from_min_max(pt(3.0, 6.0), pt(17.0, 14.0)), 1.0, Color32::from_rgba_unmultiplied(255, 220, 0, 150));
            rrect(3.0, 6.0, 17.0, 14.0, 1.0);
        }
        Icon::Spotlight => {
            p.rect_filled(Rect::from_min_max(pt(2.0, 3.0), pt(18.0, 17.0)), 2.0, soft);
            p.rect_filled(Rect::from_min_max(pt(6.0, 7.0), pt(14.0, 13.0)), 1.0, Color32::from_gray(240));
            rrect(6.0, 7.0, 14.0, 13.0, 1.0);
        }
        Icon::Blur => {
            for (i, r) in [7.5f32, 5.0, 2.5].iter().enumerate() {
                p.circle_filled(pt(10.0, 10.0), r * s, color.gamma_multiply(0.25 + 0.25 * i as f32));
            }
        }
        Icon::Pixelate => {
            for y in 0..3 {
                for x in 0..3 {
                    let c = if (x + y) % 2 == 0 { color } else { soft };
                    p.rect_filled(Rect::from_min_size(pt(3.5 + x as f32 * 4.5, 3.5 + y as f32 * 4.5), vec2(4.3 * s, 4.3 * s)), 0.0, c);
                }
            }
        }
        Icon::Eye | Icon::EyeOff => {
            let top = arc(10.0, 16.0, 9.0, -150.0, -30.0);
            let bot = arc(10.0, 4.0, 9.0, 30.0, 150.0);
            p.add(Shape::line(top, st));
            p.add(Shape::line(bot, st));
            circle(10.0, 10.0, 2.3);
            if icon == Icon::EyeOff {
                line(&[(3.5, 16.5), (16.5, 3.5)]);
            }
        }
        Icon::Layers => {
            closed(&[(10.0, 3.0), (17.0, 7.0), (10.0, 11.0), (3.0, 7.0)]);
            line(&[(3.0, 10.5), (10.0, 14.5), (17.0, 10.5)]);
            line(&[(3.0, 14.0), (10.0, 18.0), (17.0, 14.0)]);
        }
        Icon::Up => {
            line(&[(5.0, 11.0), (10.0, 6.0), (15.0, 11.0)]);
            line(&[(5.0, 15.0), (15.0, 15.0)]);
        }
        Icon::Down => {
            line(&[(5.0, 9.0), (10.0, 14.0), (15.0, 9.0)]);
            line(&[(5.0, 5.0), (15.0, 5.0)]);
        }
        Icon::Duplicate => {
            rrect(6.5, 6.5, 17.0, 17.0, 1.5);
            line(&[(4.0, 13.5), (3.0, 13.5), (3.0, 3.0), (13.5, 3.0), (13.5, 4.0)]);
        }
        Icon::Group | Icon::Ungroup => {
            if icon == Icon::Group {
                for (a, b) in [((2.0, 2.0), (18.0, 2.0)), ((18.0, 2.0), (18.0, 18.0)), ((18.0, 18.0), (2.0, 18.0)), ((2.0, 18.0), (2.0, 2.0))] {
                    let n = 5;
                    for i in 0..n {
                        let t0 = i as f32 / n as f32;
                        let t1 = t0 + 0.5 / n as f32;
                        line(&[(a.0 + (b.0 - a.0) * t0, a.1 + (b.1 - a.1) * t0), (a.0 + (b.0 - a.0) * t1, a.1 + (b.1 - a.1) * t1)]);
                    }
                }
                rrect(5.0, 5.0, 11.0, 11.0, 1.0);
                rrect(9.0, 9.0, 15.0, 15.0, 1.0);
            } else {
                rrect(2.5, 2.5, 9.5, 9.5, 1.0);
                rrect(10.5, 10.5, 17.5, 17.5, 1.0);
            }
        }
        Icon::Star => {
            let pts: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { 8.0 } else { 3.6 };
                    let a = (-90.0 + i as f32 * 36.0f32).to_radians();
                    (10.0 + r * a.cos(), 10.5 + r * a.sin())
                })
                .collect();
            closed(&pts);
        }
        Icon::Check => line(&[(4.0, 10.5), (8.0, 14.5), (16.0, 6.0)]),
        Icon::Plus => {
            line(&[(10.0, 4.0), (10.0, 16.0)]);
            line(&[(4.0, 10.0), (16.0, 10.0)]);
        }
        Icon::Export => {
            line(&[(4.0, 9.0), (4.0, 17.0), (16.0, 17.0), (16.0, 9.0)]);
            line(&[(10.0, 13.0), (10.0, 3.0)]);
            line(&[(6.5, 6.5), (10.0, 3.0), (13.5, 6.5)]);
        }
        Icon::Printer => {
            line(&[(5.5, 8.0), (5.5, 2.5), (14.5, 2.5), (14.5, 8.0)]);
            line(&[(5.5, 14.5), (3.0, 14.5), (3.0, 8.0), (17.0, 8.0), (17.0, 14.5), (14.5, 14.5)]);
            closed(&[(5.5, 11.5), (14.5, 11.5), (14.5, 17.5), (5.5, 17.5)]);
            line(&[(7.5, 14.0), (12.5, 14.0)]);
        }
        Icon::Pin => {
            closed(&[(7.0, 2.5), (13.0, 2.5), (12.0, 8.0), (15.0, 11.0), (5.0, 11.0), (8.0, 8.0)]);
            line(&[(10.0, 11.0), (10.0, 17.5)]);
        }
        Icon::NewWindow => {
            rrect(2.5, 5.5, 14.5, 17.5, 1.5);
            line(&[(6.0, 2.5), (17.5, 2.5), (17.5, 14.0)]);
        }
        Icon::Crop => {
            line(&[(6.0, 2.5), (6.0, 14.0), (17.5, 14.0)]);
            line(&[(2.5, 6.0), (14.0, 6.0), (14.0, 17.5)]);
        }
        Icon::Viewer => {
            rrect(2.5, 4.0, 17.5, 16.0, 2.0);
            circle(10.0, 10.0, 3.0);
        }
        Icon::Camera => {
            rrect(2.5, 6.0, 17.5, 16.0, 2.0);
            line(&[(7.0, 6.0), (8.5, 3.5), (11.5, 3.5), (13.0, 6.0)]);
            circle(10.0, 11.0, 3.2);
        }
        Icon::Vignette => {
            // A frame whose corners are shaded, with a clear oval in the middle.
            rrect(2.5, 4.0, 17.5, 16.0, 1.5);
            let shade = color.gamma_multiply(0.55);
            filled(&[(2.5, 4.0), (7.0, 4.0), (2.5, 8.0)], shade);
            filled(&[(17.5, 4.0), (13.0, 4.0), (17.5, 8.0)], shade);
            filled(&[(2.5, 16.0), (7.0, 16.0), (2.5, 12.0)], shade);
            filled(&[(17.5, 16.0), (13.0, 16.0), (17.5, 12.0)], shade);
            let ov: Vec<Pos2> = (0..32).map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                pt(10.0 + 5.0 * a.cos(), 10.0 + 3.6 * a.sin())
            }).collect();
            p.add(Shape::closed_line(ov, Stroke::new((1.0 * s).max(1.0), color)));
        }
        Icon::Magnifier => {
            circle(8.5, 8.5, 5.5);
            line(&[(12.5, 12.5), (17.5, 17.5)]);
            line(&[(6.0, 8.5), (11.0, 8.5)]);
            line(&[(8.5, 6.0), (8.5, 11.0)]);
        }
        Icon::Shutter => {
            // Outer ring, a hexagonal opening and six curved-looking blades
            // (each blade edge runs from a corner of the opening to the ring).
            let (cx, cy, ro, ri) = (10.0f32, 10.0f32, 8.0f32, 3.4f32);
            p.circle_stroke(pt(cx, cy), ro * s, st);
            let corner = |i: usize, r: f32, off: f32| {
                let a = (i as f32 * 60.0 + off).to_radians();
                (cx + r * a.cos(), cy + r * a.sin())
            };
            let hex: Vec<(f32, f32)> = (0..6).map(|i| corner(i, ri, 0.0)).collect();
            closed(&hex);
            for i in 0..6 {
                let a = corner(i, ri, 0.0);
                let b = corner(i, ro, 52.0);
                line(&[a, b]);
            }
        }
        Icon::Monitor => {
            rrect(2.5, 3.5, 17.5, 13.5, 1.5);
            line(&[(10.0, 13.5), (10.0, 16.5)]);
            line(&[(6.5, 16.5), (13.5, 16.5)]);
        }
        Icon::Eyedropper => {
            line(&[(4.0, 16.0), (11.5, 8.5)]);
            line(&[(9.5, 6.5), (13.5, 10.5)]);
            filled(&[(11.0, 6.0), (14.0, 3.0), (17.0, 6.0), (14.0, 9.0)], color);
            dot(4.0, 16.0, 1.2);
        }
        Icon::CloneStamp => {
            rrect(4.0, 12.0, 16.0, 15.5, 1.0);
            line(&[(3.0, 17.5), (17.0, 17.5)]);
            line(&[(8.5, 12.0), (8.5, 8.0)]);
            line(&[(11.5, 12.0), (11.5, 8.0)]);
            circle(10.0, 5.5, 2.8);
        }
        Icon::Patch => {
            p.rect_stroke(Rect::from_min_max(pt(3.0, 3.0), pt(11.0, 11.0)), CornerRadius::same((1.5 * s) as u8), Stroke::new(w, soft), StrokeKind::Middle);
            rrect(9.0, 9.0, 17.0, 17.0, 1.5);
            line(&[(9.5, 5.5), (14.0, 5.5), (14.0, 8.0)]);
            line(&[(12.5, 6.8), (14.0, 8.3), (15.5, 6.8)]);
        }
    }
}

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

pub const ACCENT: Color32 = Color32::from_rgb(76, 154, 255);
pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(0, 103, 192);

pub struct Palette {
    pub chrome: Color32,
    pub chrome_border: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub hover: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
}

/// Background of dialogs, menus and the histogram (same tone as the chrome, nearly opaque).
pub fn window_fill(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(36, 37, 41) } else { Color32::from_rgb(250, 250, 252) }
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            chrome: Color32::from_rgba_unmultiplied(36, 37, 41, 232),
            chrome_border: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            text: Color32::from_rgb(235, 236, 240),
            text_dim: Color32::from_rgb(160, 164, 172),
            hover: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            accent: ACCENT,
            accent_text: Color32::WHITE,
        }
    } else {
        Palette {
            chrome: Color32::from_rgba_unmultiplied(250, 250, 252, 232),
            chrome_border: Color32::from_rgba_unmultiplied(0, 0, 0, 30),
            text: Color32::from_rgb(28, 30, 34),
            text_dim: Color32::from_rgb(96, 100, 108),
            hover: Color32::from_rgba_unmultiplied(0, 0, 0, 18),
            accent: ACCENT_LIGHT,
            accent_text: Color32::WHITE,
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, dark: bool, scale: f32) {
    // Pin the theme explicitly: without this egui follows the Windows light/dark
    // setting and shows its own default colours (poor contrast) until the
    // theme is toggled, which is what happened on some PCs.
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    ctx.set_visuals_of(egui::Theme::Dark, build_visuals(true));
    ctx.set_visuals_of(egui::Theme::Light, build_visuals(false));
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        // No gradient fades at the ends of scrolling areas (they flickered on the thumbnail strip).
        s.spacing.scroll.fade.strength = 0.0;
        // A thin scroll bar stays visible wherever there is more to scroll (before, it
        // appeared only under the mouse, so long panels looked cut off).
        s.spacing.scroll.dormant_handle_opacity = 0.45;
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(20.0));
    });
    ctx.set_zoom_factor(scale.clamp(0.6, 2.0));
}

fn build_visuals(dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let pal = palette(dark);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    // Windows, menus and panels share the same chrome colour; dialogs are
    // almost opaque so text never mixes with what is behind them.
    v.window_fill = window_fill(dark);
    v.panel_fill = window_fill(dark);
    v.override_text_color = Some(pal.text);
    // Windows and menus without borders (0 px frame).
    v.window_stroke = Stroke::NONE;
    v.selection.bg_fill = pal.accent.gamma_multiply(if dark { 0.55 } else { 0.35 });
    v.selection.stroke = Stroke::new(1.0, pal.accent);
    v.hyperlink_color = pal.accent;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(6);
    }
    if dark {
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(52, 54, 60);
        v.widgets.inactive.bg_fill = Color32::from_rgb(52, 54, 60);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(66, 69, 76);
        v.widgets.hovered.bg_fill = Color32::from_rgb(66, 69, 76);
        v.extreme_bg_color = Color32::from_rgb(22, 23, 26);
        v.faint_bg_color = Color32::from_rgb(40, 41, 46);
    } else {
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(228, 230, 236);
        v.widgets.inactive.bg_fill = Color32::from_rgb(228, 230, 236);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(214, 218, 226);
        v.widgets.hovered.bg_fill = Color32::from_rgb(214, 218, 226);
    }
    v
}

/// Uses Segoe UI for the interface when available (native Windows look).
pub fn install_ui_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let dir = crate::fonts::fonts_dir();
    let mut add = |key: &str, file: &str, family: egui::FontFamily, first: bool| {
        if let Ok(b) = std::fs::read(dir.join(file)) {
            defs.font_data.insert(key.into(), std::sync::Arc::new(egui::FontData::from_owned(b)));
            let list = defs.families.entry(family).or_default();
            if first {
                list.insert(0, key.into());
            } else {
                list.push(key.into());
            }
        }
    };
    add("segoe", "segoeui.ttf", egui::FontFamily::Proportional, true);
    add("segoe-sb", "seguisb.ttf", egui::FontFamily::Name("semibold".into()), true);
    add("segoe-b", "segoeuib.ttf", egui::FontFamily::Name("semibold".into()), false);
    add("segoe-sym", "seguisym.ttf", egui::FontFamily::Proportional, false);
    // Make sure the named family always resolves.
    let prop = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    defs.families.entry(egui::FontFamily::Name("semibold".into())).or_default().extend(prop);
    ctx.set_fonts(defs);
}

pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

/// Round icon button used in the floating toolbars.
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, selected: bool, enabled: bool) -> Response {
    let size = vec2(34.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let dark = ui.visuals().dark_mode;
    let pal = palette(dark);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect.shrink(1.0), CornerRadius::same(8), pal.accent);
        } else if resp.hovered() && enabled {
            p.rect_filled(rect.shrink(1.0), CornerRadius::same(8), pal.hover);
        }
        let col = if !enabled {
            pal.text_dim.gamma_multiply(0.5)
        } else if selected {
            pal.accent_text
        } else {
            pal.text
        };
        paint(p, Rect::from_center_size(rect.center(), vec2(20.0, 20.0)), icon, col);
    }
    let tip = crate::i18n::tr(tip);
    resp.on_hover_text(tip)
}

/// Large welcome-screen tile.
pub fn tile_button(ui: &mut Ui, icon: Icon, title: &str, sub: &str) -> Response {
    tile_button_w(ui, icon, title, sub, 200.0)
}

/// Start-screen tile with its keyboard shortcut written under the description.
pub fn tile_button_key(ui: &mut Ui, icon: Icon, title: &str, sub: &str, key: &str, width: f32) -> Response {
    let size = vec2(width, 128.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let dark = ui.visuals().dark_mode;
    let pal = palette(dark);
    let p = ui.painter();
    let bg = if resp.hovered() { pal.hover.gamma_multiply(2.0) } else { pal.hover };
    p.rect(rect, CornerRadius::same(12), bg, Stroke::new(1.0, pal.chrome_border), StrokeKind::Inside);
    paint(p, Rect::from_center_size(rect.left_top() + vec2(30.0, 32.0), vec2(26.0, 26.0)), icon, pal.accent);
    p.text(rect.left_top() + vec2(18.0, 60.0), egui::Align2::LEFT_TOP, crate::i18n::tr(title), semibold(15.0), pal.text);
    let g = p.layout(sub.to_string(), egui::FontId::proportional(11.5), pal.text_dim, width - 30.0);
    p.galley(rect.left_top() + vec2(18.0, 82.0), g, pal.text_dim);
    if !key.is_empty() {
        let kg = p.layout_no_wrap(key.to_string(), semibold(11.0), pal.accent);
        let kr = Rect::from_min_size(rect.left_top() + vec2(16.0, 101.0), kg.size() + vec2(10.0, 4.0));
        p.rect(kr, CornerRadius::same(4), pal.accent.gamma_multiply(0.14), Stroke::new(1.0, pal.accent.gamma_multiply(0.5)), StrokeKind::Inside);
        p.galley(kr.min + vec2(5.0, 2.0), kg, pal.accent);
    }
    resp
}

pub fn tile_button_w(ui: &mut Ui, icon: Icon, title: &str, sub: &str, width: f32) -> Response {
    let size = vec2(width, 110.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let dark = ui.visuals().dark_mode;
    let pal = palette(dark);
    let p = ui.painter();
    let bg = if resp.hovered() { pal.hover.gamma_multiply(2.0) } else { pal.hover };
    p.rect(rect, CornerRadius::same(12), bg, Stroke::new(1.0, pal.chrome_border), StrokeKind::Inside);
    paint(p, Rect::from_center_size(rect.left_top() + vec2(30.0, 32.0), vec2(26.0, 26.0)), icon, pal.accent);
    p.text(rect.left_top() + vec2(18.0, 60.0), egui::Align2::LEFT_TOP, crate::i18n::tr(title), semibold(15.0), pal.text);
    let g = p.layout(sub.to_string(), egui::FontId::proportional(11.5), pal.text_dim, width - 30.0);
    p.galley(rect.left_top() + vec2(18.0, 82.0), g, pal.text_dim);
    resp
}

/// Window / taskbar icon (metallic grey-blue badge, see icon_art.rs).
pub fn app_icon() -> egui::IconData {
    let img = crate::icon_art::render_icon(128);
    let (w, h) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width: w, height: h }
}

/// The application logo as a texture (cached).
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("app-logo-texture");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let img = crate::icon_art::render_icon(256);
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    let t = ctx.load_texture("app-logo", ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}
