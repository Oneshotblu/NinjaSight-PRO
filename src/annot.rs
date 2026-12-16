//! Annotation objects: data model (serialized in .pvp projects), geometry,
//! hit-testing and transforms. All coordinates are in image pixels of the
//! displayed (rotated) image.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct P {
    pub x: f32,
    pub y: f32,
}

impl P {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn add(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
    pub fn sub(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
    pub fn mul(self, k: f32) -> P {
        P::new(self.x * k, self.y * k)
    }
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn dist(self, o: P) -> f32 {
        self.sub(o).len()
    }
    pub fn norm(self) -> P {
        let l = self.len();
        if l < 1e-6 { P::new(1.0, 0.0) } else { self.mul(1.0 / l) }
    }
    pub fn perp(self) -> P {
        P::new(-self.y, self.x)
    }
    pub fn rotate_around(self, c: P, deg: f32) -> P {
        if deg == 0.0 {
            return self;
        }
        let (s, co) = deg.to_radians().sin_cos();
        let d = self.sub(c);
        P::new(c.x + d.x * co - d.y * s, c.y + d.x * s + d.y * co)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub fn from_points(a: P, b: P) -> R {
        R { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
    }
    pub fn center(&self) -> P {
        P::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn min(&self) -> P {
        P::new(self.x, self.y)
    }
    pub fn max(&self) -> P {
        P::new(self.x + self.w, self.y + self.h)
    }
    pub fn contains(&self, p: P) -> bool {
        p.x >= self.x && p.y >= self.y && p.x <= self.x + self.w && p.y <= self.y + self.h
    }
    pub fn expand(&self, m: f32) -> R {
        R { x: self.x - m, y: self.y - m, w: self.w + 2.0 * m, h: self.h + 2.0 * m }
    }
    pub fn union(&self, o: &R) -> R {
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        R { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
    pub fn intersects(&self, o: &R) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
    pub fn corners(&self) -> [P; 4] {
        [
            P::new(self.x, self.y),
            P::new(self.x + self.w, self.y),
            P::new(self.x + self.w, self.y + self.h),
            P::new(self.x, self.y + self.h),
        ]
    }
    /// Maps a point from this rect to another one proportionally.
    pub fn map_to(&self, p: P, to: &R) -> P {
        let fx = if self.w.abs() < 1e-6 { 0.0 } else { (p.x - self.x) / self.w };
        let fy = if self.h.abs() < 1e-6 { 0.0 } else { (p.y - self.y) / self.h };
        P::new(to.x + fx * to.w, to.y + fy * to.h)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HighlightMode {
    /// Translucent colour over the area (marker pen).
    #[default]
    Color,
    /// Darkens everything outside the area (rectangle).
    Spotlight,
    /// Like Spotlight with a round (elliptical) area.
    SpotlightRound,
}

impl HighlightMode {
    pub fn is_spotlight(self) -> bool {
        matches!(self, HighlightMode::Spotlight | HighlightMode::SpotlightRound)
    }
}

/// Where the number badge of a numbered text box sits: the 4 corners and the
/// middles of the 4 sides.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NumberPos {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl NumberPos {
    pub const ALL: [NumberPos; 8] = [NumberPos::TopLeft, NumberPos::Top, NumberPos::TopRight, NumberPos::Right, NumberPos::BottomRight, NumberPos::Bottom, NumberPos::BottomLeft, NumberPos::Left];

    /// Fractions (0..1) of the box width and height.
    pub fn frac(self) -> (f32, f32) {
        match self {
            NumberPos::TopLeft => (0.0, 0.0),
            NumberPos::Top => (0.5, 0.0),
            NumberPos::TopRight => (1.0, 0.0),
            NumberPos::Right => (1.0, 0.5),
            NumberPos::BottomRight => (1.0, 1.0),
            NumberPos::Bottom => (0.5, 1.0),
            NumberPos::BottomLeft => (0.0, 1.0),
            NumberPos::Left => (0.0, 0.5),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NumberPos::TopLeft => "Top left",
            NumberPos::Top => "Top",
            NumberPos::TopRight => "Top right",
            NumberPos::Right => "Right",
            NumberPos::BottomRight => "Bottom right",
            NumberPos::Bottom => "Bottom",
            NumberPos::BottomLeft => "Bottom left",
            NumberPos::Left => "Left",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NumberStyle {
    #[default]
    Numeric,
    Letters,
    Roman,
}

impl NumberStyle {
    pub fn format(self, n: u32) -> String {
        match self {
            NumberStyle::Numeric => n.to_string(),
            NumberStyle::Letters => {
                let mut n = n.max(1);
                let mut s = String::new();
                while n > 0 {
                    let r = ((n - 1) % 26) as u8;
                    s.insert(0, (b'A' + r) as char);
                    n = (n - 1) / 26;
                }
                s
            }
            NumberStyle::Roman => {
                let mut n = n.clamp(1, 3999);
                let table = [
                    (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
                    (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
                ];
                let mut s = String::new();
                for (v, r) in table {
                    while n >= v {
                        s.push_str(r);
                        n -= v;
                    }
                }
                s
            }
        }
    }
}

/// Line pattern for outlines, lines and shapes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DashStyle {
    #[default]
    Solid,
    Dashed,
    LongDash,
    Dotted,
    DashDot,
    DashDotDot,
}

impl DashStyle {
    pub const ALL: [DashStyle; 6] = [DashStyle::Solid, DashStyle::Dashed, DashStyle::LongDash, DashStyle::Dotted, DashStyle::DashDot, DashStyle::DashDotDot];
    pub fn label(self) -> &'static str {
        match self {
            DashStyle::Solid => "──────  Solid",
            DashStyle::Dashed => "‒ ‒ ‒ ‒  Dashed",
            DashStyle::LongDash => "── ── ──  Long dash",
            DashStyle::Dotted => "· · · · · ·  Dotted",
            DashStyle::DashDot => "‒ · ‒ · ‒  Dash-dot",
            DashStyle::DashDotDot => "‒ · · ‒ · ·  Dash-dot-dot",
        }
    }
    /// Alternating on/off lengths in multiples of the line width (0 = round dot).
    pub fn pattern(self) -> &'static [f32] {
        match self {
            DashStyle::Solid => &[],
            DashStyle::Dashed => &[3.0, 2.0],
            DashStyle::LongDash => &[7.0, 3.0],
            DashStyle::Dotted => &[0.0, 2.0],
            DashStyle::DashDot => &[4.0, 2.0, 0.0, 2.0],
            DashStyle::DashDotDot => &[4.0, 2.0, 0.0, 2.0, 0.0, 2.0],
        }
    }
}

/// Ready-made vector shapes (drawn inside their frame).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PolyKind {
    #[default]
    RoundedRect,
    Triangle,
    RightTriangle,
    Diamond,
    Parallelogram,
    Pentagon,
    Hexagon,
    Octagon,
    Star,
    Cross,
    BlockArrow,
    Heart,
}

impl PolyKind {
    pub const ALL: [PolyKind; 12] = [
        PolyKind::RoundedRect,
        PolyKind::Triangle,
        PolyKind::RightTriangle,
        PolyKind::Diamond,
        PolyKind::Parallelogram,
        PolyKind::Pentagon,
        PolyKind::Hexagon,
        PolyKind::Octagon,
        PolyKind::Star,
        PolyKind::Cross,
        PolyKind::BlockArrow,
        PolyKind::Heart,
    ];
    pub fn label(self) -> &'static str {
        match self {
            PolyKind::RoundedRect => "Rounded rectangle",
            PolyKind::Triangle => "Triangle",
            PolyKind::RightTriangle => "Right triangle",
            PolyKind::Diamond => "Diamond",
            PolyKind::Parallelogram => "Parallelogram",
            PolyKind::Pentagon => "Pentagon",
            PolyKind::Hexagon => "Hexagon",
            PolyKind::Octagon => "Octagon",
            PolyKind::Star => "Star",
            PolyKind::Cross => "Cross",
            PolyKind::BlockArrow => "Block arrow",
            PolyKind::Heart => "Heart",
        }
    }

    /// Outline in the unit square (0..1).
    pub fn unit_points(self) -> Vec<(f32, f32)> {
        let ngon = |n: usize, start: f32| -> Vec<(f32, f32)> {
            (0..n)
                .map(|i| {
                    let a = (start + i as f32 * 360.0 / n as f32).to_radians();
                    (0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin())
                })
                .collect()
        };
        match self {
            PolyKind::RoundedRect => vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            PolyKind::Triangle => vec![(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)],
            PolyKind::RightTriangle => vec![(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            PolyKind::Diamond => vec![(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)],
            PolyKind::Parallelogram => vec![(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)],
            PolyKind::Pentagon => ngon(5, -90.0),
            PolyKind::Hexagon => ngon(6, 0.0),
            PolyKind::Octagon => ngon(8, 22.5),
            PolyKind::Star => (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { 0.5 } else { 0.2 };
                    let a = (-90.0 + i as f32 * 36.0f32).to_radians();
                    (0.5 + r * a.cos(), 0.53 + r * a.sin())
                })
                .collect(),
            PolyKind::Cross => {
                let (a, b) = (1.0 / 3.0, 2.0 / 3.0);
                vec![(a, 0.0), (b, 0.0), (b, a), (1.0, a), (1.0, b), (b, b), (b, 1.0), (a, 1.0), (a, b), (0.0, b), (0.0, a), (a, a)]
            }
            PolyKind::BlockArrow => vec![(0.0, 0.3), (0.6, 0.3), (0.6, 0.0), (1.0, 0.5), (0.6, 1.0), (0.6, 0.7), (0.0, 0.7)],
            PolyKind::Heart => {
                let pts: Vec<(f32, f32)> = (0..72)
                    .map(|i| {
                        let t = i as f32 / 72.0 * std::f32::consts::TAU;
                        let x = 16.0 * t.sin().powi(3);
                        let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                        (x, -y)
                    })
                    .collect();
                let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
                let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
                pts.iter().map(|(x, y)| ((x - x0) / (x1 - x0), (y - y0) / (y1 - y0))).collect()
            }
        }
    }
}

/// Outline of a vector shape in image coordinates.
pub fn polygon_points(r: &R, kind: PolyKind, rot: f32, corner_radius: f32) -> Vec<P> {
    if kind == PolyKind::RoundedRect {
        return rounded_rect_poly(r, corner_radius.max(r.w.min(r.h) * 0.12), rot);
    }
    let c = r.center();
    kind.unit_points().into_iter().map(|(x, y)| P::new(r.x + x * r.w, r.y + y * r.h).rotate_around(c, rot)).collect()
}

pub fn point_in_polygon(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y + 1e-12) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    Polygon { rect: R, kind: PolyKind },
    Text { rect: R, text: String },
    Callout { rect: R, tail: P, text: String },
    Pen { points: Vec<P> },
    Highlighter { points: Vec<P> },
    Line { a: P, b: P },
    Arrow { a: P, b: P, double: bool },
    Rect { rect: R },
    Ellipse { rect: R },
    Marker { center: P, radius: f32, number: u32 },
    Highlight { rect: R, mode: HighlightMode },
    Blur { rect: R, radius: f32 },
    Pixelate { rect: R, block: f32 },
    /// A sign or icon from the symbol library (`crate::symbols`), drawn in its frame.
    Symbol { rect: R, kind: String },
    /// Darkens (or tints) the picture around the ellipse inscribed in `rect`,
    /// fading over `softness` (0..1); colour and strength = style.fill.
    Vignette { rect: R, softness: f32 },
    /// Round magnifying lens (circle inscribed in `rect`) showing the area around
    /// `source` enlarged `zoom` times.
    Magnifier { rect: R, source: P, zoom: f32 },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Style {
    /// Outline / line colour (RGBA).
    pub stroke: [u8; 4],
    /// Fill colour (RGBA, alpha 0 = no fill).
    pub fill: [u8; 4],
    /// Line thickness in image pixels.
    pub width: f32,
    /// Whole-object opacity 0..1.
    pub opacity: f32,
    pub font: String,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub align: TextAlign,
    pub text_color: [u8; 4],
    pub text_bg: [u8; 4],
    pub border: bool,
    pub border_color: [u8; 4],
    pub border_width: f32,
    pub corner_radius: f32,
    pub padding: f32,
    pub shadow: bool,
    /// Optional number badge shown on text boxes.
    pub number: Option<u32>,
    /// Line pattern of outlines, lines and shapes.
    pub dash: DashStyle,
    pub number_style: NumberStyle,
    /// Arrow tip at the end point.
    pub arrow_head: ArrowHead,
    /// Arrow tip at the start point (`Auto`: same as the end for double arrows, none otherwise).
    pub arrow_tail: ArrowHead,
    /// Arrow tip size multiplier (1 = normal).
    pub head_size: f32,
    /// Arrow line gets thinner towards its start.
    pub taper: bool,
    /// White contour around lines and arrows (readable on any background).
    pub outline: bool,
    /// Shadow distance multiplier (1 = normal).
    pub shadow_dist: f32,
    /// Colour of the number in markers and number badges (alpha 0 = automatic:
    /// white or dark depending on the fill).
    pub label_color: [u8; 4],
    /// Where the number badge of a numbered text box sits.
    pub number_pos: NumberPos,
}

/// Shape of an arrow tip.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ArrowHead {
    #[default]
    Triangle,
    Barbed,
    Open,
    Circle,
    Diamond,
    Bar,
    None,
    Auto,
}

impl ArrowHead {
    pub const CHOICES: [ArrowHead; 7] = [ArrowHead::Triangle, ArrowHead::Barbed, ArrowHead::Open, ArrowHead::Circle, ArrowHead::Diamond, ArrowHead::Bar, ArrowHead::None];
    pub fn label(self) -> &'static str {
        match self {
            ArrowHead::Triangle => "▶ Triangle",
            ArrowHead::Barbed => "➤ Barbed",
            ArrowHead::Open => "> Open",
            ArrowHead::Circle => "● Dot",
            ArrowHead::Diamond => "◆ Diamond",
            ArrowHead::Bar => "| Bar",
            ArrowHead::None => "— None",
            ArrowHead::Auto => "Same as end",
        }
    }
}

/// One drawable part of an arrow.
pub enum ArrowPart {
    /// Filled polygon.
    Fill(Vec<P>),
    /// Stroked open polyline (with the line width).
    Line(Vec<P>),
    /// Filled circle.
    Dot(P, f32),
}

/// Full arrow geometry for any tip shapes: the shaft (a line, or a filled wedge
/// when tapered) and the tips.
pub fn arrow_parts(a: P, b: P, st: &Style, double: bool) -> Vec<ArrowPart> {
    let len = a.dist(b).max(0.01);
    let w = st.width.max(0.5);
    let k = st.head_size.clamp(0.3, 4.0);
    let end = st.arrow_head;
    let start = match st.arrow_tail {
        ArrowHead::Auto => {
            if double { end } else { ArrowHead::None }
        }
        h => h,
    };
    let two = start != ArrowHead::None && end != ArrowHead::None;
    let head_len = ((w * 3.2 + 8.0) * k).min(len * if two { 0.45 } else { 0.6 });
    let half = head_len * 0.55;
    let dir = b.sub(a).norm();
    let mut parts = Vec::new();
    // Tip at `tip`, pointing along `d`; returns how far the shaft must stop before the tip.
    let tip = |tip: P, d: P, kind: ArrowHead, parts: &mut Vec<ArrowPart>| -> f32 {
        let n = d.perp();
        let base = tip.sub(d.mul(head_len));
        match kind {
            ArrowHead::Triangle | ArrowHead::Auto => {
                parts.push(ArrowPart::Fill(vec![tip, base.add(n.mul(half)), base.sub(n.mul(half))]));
                head_len * 0.8
            }
            ArrowHead::Barbed => {
                let back = tip.sub(d.mul(head_len * 1.1));
                parts.push(ArrowPart::Fill(vec![tip, back.add(n.mul(half)), tip.sub(d.mul(head_len * 0.62)), back.sub(n.mul(half))]));
                head_len * 0.62
            }
            ArrowHead::Open => {
                let p = tip.sub(d.mul(w * 0.5));
                parts.push(ArrowPart::Line(vec![base.add(n.mul(half)), p, base.sub(n.mul(half))]));
                w * 0.5
            }
            ArrowHead::Circle => {
                let r = (half * 0.7).max(w);
                parts.push(ArrowPart::Dot(tip.sub(d.mul(r)), r));
                r
            }
            ArrowHead::Diamond => {
                let m = tip.sub(d.mul(head_len * 0.6));
                parts.push(ArrowPart::Fill(vec![tip, m.add(n.mul(half * 0.75)), tip.sub(d.mul(head_len * 1.2)), m.sub(n.mul(half * 0.75))]));
                head_len * 1.1
            }
            ArrowHead::Bar => {
                parts.push(ArrowPart::Line(vec![tip.add(n.mul(half)), tip.sub(n.mul(half))]));
                0.0
            }
            ArrowHead::None => 0.0,
        }
    };
    let cut_end = tip(b, dir, end, &mut parts);
    let cut_start = tip(a, dir.mul(-1.0), start, &mut parts);
    let s = a.add(dir.mul(cut_start.min(len * 0.5)));
    let e = b.sub(dir.mul(cut_end.min(len * 0.5)));
    let shaft = if st.taper {
        let n = dir.perp();
        let (w0, w1) = (w * 0.15, w * 1.15);
        ArrowPart::Fill(vec![s.add(n.mul(w0 / 2.0)), e.add(n.mul(w1 / 2.0)), e.sub(n.mul(w1 / 2.0)), s.sub(n.mul(w0 / 2.0))])
    } else {
        ArrowPart::Line(vec![s, e])
    };
    parts.insert(0, shaft);
    parts
}

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke: [232, 37, 37, 255],
            fill: [0, 0, 0, 0],
            width: 4.0,
            opacity: 1.0,
            font: "Segoe UI".into(),
            font_size: 28.0,
            bold: false,
            italic: false,
            align: TextAlign::Left,
            text_color: [20, 20, 20, 255],
            text_bg: [255, 249, 196, 235],
            border: true,
            border_color: [232, 37, 37, 255],
            border_width: 2.0,
            corner_radius: 6.0,
            padding: 10.0,
            shadow: false,
            number: None,
            dash: DashStyle::Solid,
            number_style: NumberStyle::Numeric,
            arrow_head: ArrowHead::Triangle,
            arrow_tail: ArrowHead::Auto,
            head_size: 1.0,
            taper: false,
            outline: false,
            shadow_dist: 1.0,
            label_color: [0, 0, 0, 0],
            number_pos: NumberPos::TopLeft,
        }
    }
}

/// Shadow offset (image pixels) for vector objects.
pub fn shadow_offset(st: &Style) -> f32 {
    ((st.width * 0.9 + 3.0) * st.shadow_dist.clamp(0.2, 5.0)).max(1.5)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub group: Option<u64>,
    /// Rotation in degrees around the centre (rect-based objects only).
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub style: Style,
    pub shape: Shape,
    /// Vectorized pen stroke: its editable Bézier curve (the points follow it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<CurveNode>,
    /// Unknown fields written by newer versions are kept when saving again.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u64,
    pub name: String,
    #[serde(default = "yes")]
    pub expanded: bool,
}

/// Which handle of a selection box is being dragged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    Corner(u8), // 0 TL, 1 TR, 2 BR, 3 BL
    Edge(u8),   // 0 top, 1 right, 2 bottom, 3 left
    Start,
    End,
    Tail,
    Rotate,
    /// Vector pen curve: a point, and its incoming / outgoing direction handle.
    Node(u16),
    CtlIn(u16),
    CtlOut(u16),
}

pub fn kind_label(s: &Shape) -> &'static str {
    match s {
        Shape::Text { .. } => "Text",
        Shape::Callout { .. } => "Callout",
        Shape::Pen { .. } => "Pen",
        Shape::Highlighter { .. } => "Highlighter",
        Shape::Line { .. } => "Line",
        Shape::Arrow { double: false, .. } => "Arrow",
        Shape::Arrow { double: true, .. } => "Double arrow",
        Shape::Rect { .. } => "Rectangle",
        Shape::Polygon { kind, .. } => kind.label(),
        Shape::Ellipse { .. } => "Ellipse",
        Shape::Marker { number: 0, .. } => "Point",
        Shape::Marker { .. } => "Marker",
        Shape::Highlight { mode: HighlightMode::Color, .. } => "Highlight",
        Shape::Highlight { mode: HighlightMode::Spotlight, .. } => "Spotlight",
        Shape::Highlight { mode: HighlightMode::SpotlightRound, .. } => "Round spotlight",
        Shape::Blur { .. } => "Blur",
        Shape::Pixelate { .. } => "Pixelate",
        Shape::Symbol { kind, .. } => crate::symbols::find(kind).map(|d| d.label).unwrap_or("Symbol"),
        Shape::Vignette { .. } => "Vignette",
        Shape::Magnifier { .. } => "Magnifier",
    }
}

impl Annotation {
    pub fn new(id: u64, shape: Shape, style: Style) -> Self {
        Self {
            id,
            name: String::new(),
            visible: true,
            locked: false,
            group: None,
            rotation: 0.0,
            style,
            shape,
            curve: Vec::new(),
            extra: Default::default(),
        }
    }

    /// Applies `f` to the points and handles of a vector curve.
    pub fn map_curve(&mut self, f: &dyn Fn(P) -> P) {
        for n in self.curve.iter_mut() {
            n.p = f(n.p);
            n.c_in = f(n.c_in);
            n.c_out = f(n.c_out);
        }
    }

    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let base = kind_label(&self.shape);
        match &self.shape {
            Shape::Text { text, .. } | Shape::Callout { text, .. } => {
                let first: String = text.lines().next().unwrap_or("").chars().take(24).collect();
                if first.is_empty() { base.to_string() } else { format!("{base}: {first}") }
            }
            Shape::Marker { number: 0, .. } => format!("{base} #{}", self.id),
            Shape::Marker { number, .. } => format!("{base} {}", self.style.number_style.format(*number)),
            _ => format!("{base} #{}", self.id),
        }
    }

    /// Objects that can be rotated freely around their centre.
    pub fn rotatable(&self) -> bool {
        matches!(
            self.shape,
            Shape::Text { .. } | Shape::Rect { .. } | Shape::Ellipse { .. } | Shape::Polygon { .. } | Shape::Highlight { mode: HighlightMode::Color, .. } | Shape::Symbol { .. }
        )
    }

    /// Objects with a text body.
    pub fn text_mut(&mut self) -> Option<&mut String> {
        match &mut self.shape {
            Shape::Text { text, .. } | Shape::Callout { text, .. } => Some(text),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&String> {
        match &self.shape {
            Shape::Text { text, .. } | Shape::Callout { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The main rectangle (unrotated frame) for rect-based shapes.
    pub fn frame(&self) -> R {
        match &self.shape {
            Shape::Text { rect, .. }
            | Shape::Callout { rect, .. }
            | Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Polygon { rect, .. }
            | Shape::Highlight { rect, .. }
            | Shape::Blur { rect, .. }
            | Shape::Pixelate { rect, .. }
            | Shape::Symbol { rect, .. }
            | Shape::Vignette { rect, .. }
            | Shape::Magnifier { rect, .. } => *rect,
            Shape::Marker { center, radius, .. } => R { x: center.x - radius, y: center.y - radius, w: radius * 2.0, h: radius * 2.0 },
            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => R::from_points(*a, *b),
            Shape::Pen { points } | Shape::Highlighter { points } => points_bounds(points),
        }
    }

    /// Axis-aligned bounds including rotation and line thickness.
    pub fn bounds(&self) -> R {
        let f = self.frame();
        let mut b = if self.rotation != 0.0 && self.rotatable() {
            let c = f.center();
            let pts: Vec<P> = f.corners().iter().map(|p| p.rotate_around(c, self.rotation)).collect();
            points_bounds(&pts)
        } else {
            f
        };
        if let Shape::Callout { tail, .. } = &self.shape {
            b = b.union(&R { x: tail.x, y: tail.y, w: 0.0, h: 0.0 });
        }
        if let Shape::Magnifier { source, zoom, .. } = &self.shape {
            let r = magnifier_source_radius(&f, *zoom);
            b = b.union(&R { x: source.x - r, y: source.y - r, w: r * 2.0, h: r * 2.0 });
        }
        let mut pad = match &self.shape {
            Shape::Arrow { .. } => (self.style.width * 3.2 + 8.0) * self.style.head_size.max(1.0) * 0.7 + self.style.width,
            Shape::Highlighter { .. } => self.style.width * 3.0,
            _ => self.style.width / 2.0,
        };
        if self.style.outline {
            pad += self.style.width * 0.6 + 2.0;
        }
        if self.style.shadow && self.casts_vector_shadow() {
            pad += shadow_offset(&self.style) * 2.0;
        }
        b.expand(pad)
    }

    /// Lines, shapes and pen strokes whose shadow is drawn from their outline
    /// (text boxes and markers draw their own).
    pub fn casts_vector_shadow(&self) -> bool {
        matches!(
            self.shape,
            Shape::Pen { .. } | Shape::Highlighter { .. } | Shape::Line { .. } | Shape::Arrow { .. } | Shape::Rect { .. } | Shape::Ellipse { .. } | Shape::Polygon { .. } | Shape::Highlight { mode: HighlightMode::Color, .. }
        )
    }

    /// The same object in a flat shadow colour, moved by its shadow offset.
    pub fn shadow_copy(&self) -> Annotation {
        let mut s = self.clone();
        let d = shadow_offset(&self.style);
        s.translate(P::new(d, d));
        let k = [0, 0, 0, 105];
        s.style.stroke = k;
        if s.style.fill[3] > 0 {
            s.style.fill = k;
        }
        s.style.shadow = false;
        s.style.outline = false;
        s
    }

    /// Replaces the frame, scaling point-based shapes proportionally.
    pub fn set_frame(&mut self, new: R) {
        let old = self.frame();
        match &mut self.shape {
            Shape::Text { rect, .. }
            | Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Polygon { rect, .. }
            | Shape::Highlight { rect, .. }
            | Shape::Blur { rect, .. }
            | Shape::Pixelate { rect, .. }
            | Shape::Symbol { rect, .. }
            | Shape::Vignette { rect, .. }
            | Shape::Magnifier { rect, .. } => *rect = new,
            Shape::Callout { rect, tail, .. } => {
                let d = tail.sub(rect.center());
                *rect = new;
                *tail = new.center().add(d);
            }
            Shape::Marker { center, radius, .. } => {
                *center = new.center();
                *radius = (new.w.min(new.h) / 2.0).max(4.0);
            }
            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => {
                *a = old.map_to(*a, &new);
                *b = old.map_to(*b, &new);
            }
            Shape::Pen { points } | Shape::Highlighter { points } => {
                for p in points.iter_mut() {
                    *p = old.map_to(*p, &new);
                }
            }
        }
        self.map_curve(&|p| old.map_to(p, &new));
    }

    pub fn translate(&mut self, d: P) {
        match &mut self.shape {
            Shape::Text { rect, .. }
            | Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Polygon { rect, .. }
            | Shape::Highlight { rect, .. }
            | Shape::Blur { rect, .. }
            | Shape::Pixelate { rect, .. }
            | Shape::Symbol { rect, .. }
            | Shape::Vignette { rect, .. }
            // Moving a magnifier moves the lens; the magnified spot stays put.
            | Shape::Magnifier { rect, .. } => {
                rect.x += d.x;
                rect.y += d.y;
            }
            Shape::Callout { rect, tail, .. } => {
                rect.x += d.x;
                rect.y += d.y;
                *tail = tail.add(d);
            }
            Shape::Marker { center, .. } => *center = center.add(d),
            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => {
                *a = a.add(d);
                *b = b.add(d);
            }
            Shape::Pen { points } | Shape::Highlighter { points } => {
                for p in points.iter_mut() {
                    *p = p.add(d);
                }
            }
        }
        self.map_curve(&|p| p.add(d));
    }

    /// Applies a point mapping to every coordinate (used for image rotation).
    pub fn map_points(&mut self, f: &dyn Fn(P) -> P) {
        let map_rect = |r: &mut R| {
            let a = f(r.min());
            let b = f(r.max());
            *r = R::from_points(a, b);
        };
        match &mut self.shape {
            Shape::Text { rect, .. }
            | Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Polygon { rect, .. }
            | Shape::Highlight { rect, .. }
            | Shape::Blur { rect, .. }
            | Shape::Pixelate { rect, .. }
            | Shape::Symbol { rect, .. }
            | Shape::Vignette { rect, .. } => map_rect(rect),
            Shape::Callout { rect, tail, .. } | Shape::Magnifier { rect, source: tail, .. } => {
                map_rect(rect);
                *tail = f(*tail);
            }
            Shape::Marker { center, .. } => *center = f(*center),
            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => {
                *a = f(*a);
                *b = f(*b);
            }
            Shape::Pen { points } | Shape::Highlighter { points } => {
                for p in points.iter_mut() {
                    *p = f(*p);
                }
            }
        }
        self.map_curve(f);
    }

    /// Text boxes keep their reading direction when the picture is turned by a quarter:
    /// the frame is mapped so the box keeps its own width/height.
    pub fn rotate_quarter(&mut self, cw: bool, old_w: f32, old_h: f32) {
        let f = move |p: P| if cw { P::new(old_h - p.y, p.x) } else { P::new(p.y, old_w - p.x) };
        let keeps_shape = matches!(self.shape, Shape::Text { .. } | Shape::Callout { .. });
        if keeps_shape {
            let fr = self.frame();
            let c = f(fr.center());
            let new = R { x: c.x - fr.w / 2.0, y: c.y - fr.h / 2.0, w: fr.w, h: fr.h };
            if let Shape::Callout { rect, tail, .. } = &mut self.shape {
                *tail = f(*tail);
                *rect = new;
            } else if let Shape::Text { rect, .. } = &mut self.shape {
                *rect = new;
            }
        } else {
            self.map_points(&f);
        }
    }

    /// Scales coordinates and visual sizes (project resize).
    pub fn scale(&mut self, sx: f32, sy: f32) {
        let k = (sx * sy).sqrt();
        self.map_points(&|p: P| P::new(p.x * sx, p.y * sy));
        self.style.width *= k;
        self.style.font_size *= k;
        self.style.border_width *= k;
        self.style.corner_radius *= k;
        self.style.padding *= k;
        match &mut self.shape {
            Shape::Marker { radius, .. } => *radius *= k,
            Shape::Blur { radius, .. } => *radius *= k,
            Shape::Pixelate { block, .. } => *block *= k,
            _ => {}
        }
    }

    /// Hit test in image coordinates. `tol` is the click tolerance in image pixels.
    pub fn hit(&self, p: P, tol: f32) -> bool {
        if !self.visible {
            return false;
        }
        let f = self.frame();
        let lp = if self.rotatable() && self.rotation != 0.0 { p.rotate_around(f.center(), -self.rotation) } else { p };
        let w = self.style.width / 2.0 + tol;
        match &self.shape {
            Shape::Text { rect, .. } | Shape::Blur { rect, .. } | Shape::Pixelate { rect, .. } | Shape::Highlight { rect, .. } | Shape::Symbol { rect, .. } => {
                rect.expand(tol).contains(lp)
            }
            Shape::Vignette { rect, .. } => {
                // Picked on its oval edge, so clicks inside the clear area reach other objects.
                let c = rect.center();
                let v = ell_val(lp, c, rect.w / 2.0, rect.h / 2.0).sqrt();
                let band = (tol * 2.0) / (rect.w.min(rect.h) / 2.0).max(1.0);
                (v - 1.0).abs() <= band.max(0.04)
            }
            Shape::Magnifier { rect, source, zoom } => {
                let c = rect.center();
                let r = rect.w.min(rect.h) / 2.0;
                lp.dist(c) <= r + tol || lp.dist(*source) <= magnifier_source_radius(rect, *zoom) + tol
            }
            Shape::Callout { rect, tail, .. } => {
                rect.expand(tol).contains(lp) || point_in_tri(lp, callout_tail(rect, *tail)) || dist_seg(lp, rect.center(), *tail) < tol
            }
            Shape::Polygon { rect, kind } => {
                // Test in world space (the outline already includes the rotation).
                let poly = polygon_points(rect, *kind, self.rotation, self.style.corner_radius);
                if self.style.fill[3] > 0 && point_in_polygon(p, &poly) {
                    return true;
                }
                let n = poly.len();
                (0..n).any(|i| dist_seg(p, poly[i], poly[(i + 1) % n]) <= w)
            }
            Shape::Rect { rect } => {
                if self.style.fill[3] > 0 {
                    rect.expand(w).contains(lp)
                } else {
                    rect.expand(w).contains(lp) && !rect.expand(-w).contains(lp) || (rect.w < 2.0 * w || rect.h < 2.0 * w) && rect.expand(w).contains(lp)
                }
            }
            Shape::Ellipse { rect } => {
                let c = rect.center();
                let (rx, ry) = (rect.w / 2.0, rect.h / 2.0);
                let outer = ell_val(lp, c, rx + w, ry + w);
                if self.style.fill[3] > 0 {
                    outer <= 1.0
                } else {
                    let inner = ell_val(lp, c, (rx - w).max(0.1), (ry - w).max(0.1));
                    outer <= 1.0 && (inner >= 1.0 || rx < w || ry < w)
                }
            }
            Shape::Marker { center, radius, .. } => lp.dist(*center) <= radius + tol,
            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => dist_seg(lp, *a, *b) <= w.max(tol * 1.5),
            Shape::Pen { points } | Shape::Highlighter { points } => {
                let ww = if matches!(self.shape, Shape::Highlighter { .. }) { self.style.width * 1.5 + tol } else { w };
                if points.len() == 1 {
                    return points[0].dist(lp) <= ww;
                }
                points.windows(2).any(|s| dist_seg(lp, s[0], s[1]) <= ww)
            }
        }
    }
}

/// Radius of the magnified spot: the lens radius divided by the zoom.
pub fn magnifier_source_radius(lens: &R, zoom: f32) -> f32 {
    lens.w.min(lens.h) / 2.0 / zoom.max(1.0)
}

fn ell_val(p: P, c: P, rx: f32, ry: f32) -> f32 {
    let dx = (p.x - c.x) / rx.max(0.01);
    let dy = (p.y - c.y) / ry.max(0.01);
    dx * dx + dy * dy
}

pub fn points_bounds(points: &[P]) -> R {
    if points.is_empty() {
        return R::default();
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    R { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

pub fn dist_seg(p: P, a: P, b: P) -> f32 {
    let ab = b.sub(a);
    let l2 = ab.x * ab.x + ab.y * ab.y;
    if l2 < 1e-9 {
        return p.dist(a);
    }
    let t = ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2;
    let t = t.clamp(0.0, 1.0);
    p.dist(a.add(ab.mul(t)))
}

fn point_in_tri(p: P, t: Option<[P; 3]>) -> bool {
    let Some([a, b, c]) = t else { return false };
    let s = |p1: P, p2: P, p3: P| (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y);
    let d1 = s(p, a, b);
    let d2 = s(p, b, c);
    let d3 = s(p, c, a);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

// ---------------------------------------------------------------------------
// Shared geometry used by both the on-screen renderer and the exporter
// ---------------------------------------------------------------------------

/// Rectangle outline as 4 points, rotated around its centre.
pub fn rect_poly(r: &R, rot: f32) -> Vec<P> {
    let c = r.center();
    r.corners().iter().map(|p| p.rotate_around(c, rot)).collect()
}

/// Rounded rectangle as a polygon (convex), rotated.
pub fn rounded_rect_poly(r: &R, radius: f32, rot: f32) -> Vec<P> {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad < 0.5 {
        return rect_poly(r, rot);
    }
    let mut pts = Vec::with_capacity(40);
    let corners = [
        (P::new(r.x + r.w - rad, r.y + rad), -90.0f32),
        (P::new(r.x + r.w - rad, r.y + r.h - rad), 0.0),
        (P::new(r.x + rad, r.y + r.h - rad), 90.0),
        (P::new(r.x + rad, r.y + rad), 180.0),
    ];
    for (c, start) in corners {
        for i in 0..=8 {
            let a = (start + i as f32 * 90.0 / 8.0).to_radians();
            pts.push(P::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
        }
    }
    let cc = r.center();
    pts.iter().map(|p| p.rotate_around(cc, rot)).collect()
}

pub fn ellipse_poly(r: &R, rot: f32, n: usize) -> Vec<P> {
    let c = r.center();
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            P::new(c.x + r.w / 2.0 * a.cos(), c.y + r.h / 2.0 * a.sin()).rotate_around(c, rot)
        })
        .collect()
}

/// Arrow: shaft (start, end) shortened to the heads, and head triangles.
pub fn arrow_geometry(a: P, b: P, width: f32, double: bool) -> ((P, P), Vec<[P; 3]>) {
    let len = a.dist(b);
    let head_len = (width * 3.2 + 8.0).min(len * if double { 0.45 } else { 0.6 });
    let head_half = head_len * 0.55;
    let dir = b.sub(a).norm();
    let n = dir.perp();
    let mut heads = Vec::new();
    let base_b = b.sub(dir.mul(head_len));
    heads.push([b, base_b.add(n.mul(head_half)), base_b.sub(n.mul(head_half))]);
    let mut start = a;
    if double {
        let base_a = a.add(dir.mul(head_len));
        heads.push([a, base_a.sub(n.mul(head_half)), base_a.add(n.mul(head_half))]);
        start = a.add(dir.mul(head_len * 0.8));
    }
    let end = b.sub(dir.mul(head_len * 0.8));
    ((start, end), heads)
}

/// Clamp that never panics: when the range is empty (lo > hi, e.g. a box
/// thinner than the tail base while it is being drawn) the middle is used.
pub fn sclamp(v: f32, lo: f32, hi: f32) -> f32 {
    if !(lo <= hi) {
        let m = (lo + hi) / 2.0;
        return if m.is_finite() { m } else { v };
    }
    if v.is_nan() { lo } else { v.clamp(lo, hi) }
}

/// Callout tail triangle (base on the box edge facing the tip). None when the tip is inside.
pub fn callout_tail(r: &R, tip: P) -> Option<[P; 3]> {
    if r.contains(tip) {
        return None;
    }
    let c = r.center();
    let d = tip.sub(c);
    // Which edge does the ray cross?
    let tx = if d.x.abs() > 1e-6 { (r.w / 2.0) / d.x.abs() } else { f32::MAX };
    let ty = if d.y.abs() > 1e-6 { (r.h / 2.0) / d.y.abs() } else { f32::MAX };
    let base_half;
    let (b1, b2);
    if tx < ty {
        // left/right edge
        let x = if d.x > 0.0 { r.x + r.w } else { r.x };
        let y = c.y + d.y * tx;
        base_half = (r.h / 4.0).clamp(4.0, 28.0);
        let base_half = base_half.min(r.h / 2.0).max(0.5);
        let y = sclamp(y, r.y + base_half, r.y + r.h - base_half);
        b1 = P::new(x, y - base_half);
        b2 = P::new(x, y + base_half);
    } else {
        let y = if d.y > 0.0 { r.y + r.h } else { r.y };
        let x = c.x + d.x * ty;
        base_half = (r.w / 4.0).clamp(4.0, 28.0);
        let base_half = base_half.min(r.w / 2.0).max(0.5);
        let x = sclamp(x, r.x + base_half, r.x + r.w - base_half);
        b1 = P::new(x - base_half, y);
        b2 = P::new(x + base_half, y);
    }
    Some([b1, tip, b2])
}

/// Handle positions for a selected annotation, in image coordinates.
pub fn handles(a: &Annotation, rot_offset: f32) -> Vec<(Handle, P)> {
    let mut v = Vec::new();
    match &a.shape {
        Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } => {
            v.push((Handle::Start, *s));
            v.push((Handle::End, *e));
        }
        _ => {
            let f = a.frame();
            let c = f.center();
            let rot = if a.rotatable() { a.rotation } else { 0.0 };
            let cs = f.corners();
            for (i, p) in cs.iter().enumerate() {
                v.push((Handle::Corner(i as u8), p.rotate_around(c, rot)));
            }
            let mids = [
                P::new(c.x, f.y),
                P::new(f.x + f.w, c.y),
                P::new(c.x, f.y + f.h),
                P::new(f.x, c.y),
            ];
            if !matches!(a.shape, Shape::Marker { .. }) {
                for (i, p) in mids.iter().enumerate() {
                    v.push((Handle::Edge(i as u8), p.rotate_around(c, rot)));
                }
            }
            if a.rotatable() {
                v.push((Handle::Rotate, P::new(c.x, f.y - rot_offset).rotate_around(c, rot)));
            }
            if let Shape::Callout { tail, .. } | Shape::Magnifier { source: tail, .. } = &a.shape {
                v.push((Handle::Tail, *tail));
            }
        }
    }
    // Vectorized pen stroke: its curve points and their two direction handles
    // come first, so they win over the frame handles when they overlap.
    if !a.curve.is_empty() && matches!(a.shape, Shape::Pen { .. } | Shape::Highlighter { .. }) {
        let mut c = Vec::new();
        for (i, n) in a.curve.iter().enumerate() {
            let i = i as u16;
            if i > 0 {
                c.push((Handle::CtlIn(i), n.c_in));
            }
            if (i as usize) + 1 < a.curve.len() {
                c.push((Handle::CtlOut(i), n.c_out));
            }
        }
        for (i, n) in a.curve.iter().enumerate() {
            c.push((Handle::Node(i as u16), n.p));
        }
        c.extend(v);
        return c;
    }
    v
}

/// A point of a vector curve (cubic Bézier): where it passes and its two
/// direction handles (absolute image coordinates).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CurveNode {
    pub p: P,
    pub c_in: P,
    pub c_out: P,
}

/// Points along a Bézier curve, about every `px` image pixels (for drawing and hit tests).
pub fn sample_curve(nodes: &[CurveNode], px: f32) -> Vec<P> {
    if nodes.len() < 2 {
        return nodes.iter().map(|n| n.p).collect();
    }
    let mut out = Vec::new();
    for w in nodes.windows(2) {
        let (p0, p1, p2, p3) = (w[0].p, w[0].c_out, w[1].c_in, w[1].p);
        let len = p0.dist(p1) + p1.dist(p2) + p2.dist(p3);
        let steps = ((len / (2.0 * px).max(0.5)).ceil() as usize).clamp(2, 200);
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            out.push(P::new(a * p0.x + b * p1.x + c * p2.x + d * p3.x, a * p0.y + b * p1.y + c * p2.y + d * p3.y));
        }
    }
    out.push(nodes[nodes.len() - 1].p);
    out
}

/// Vector curve of a hand-drawn stroke: few points (Douglas–Peucker on the
/// smoothed stroke) with handles giving the same smooth path as Catmull-Rom.
pub fn pen_curve(points: &[P], px: f32) -> Vec<CurveNode> {
    if points.len() < 2 {
        return points.iter().map(|&p| CurveNode { p, c_in: p, c_out: p }).collect();
    }
    let smooth = pen_normalize(points, px);
    let mut ctrl = Vec::new();
    rdp(&smooth, (2.0 * px).max(0.5), &mut ctrl);
    ctrl.push(*smooth.last().unwrap());
    let n = ctrl.len();
    let get = |i: isize| ctrl[i.clamp(0, n as isize - 1) as usize];
    (0..n as isize)
        .map(|i| {
            let (prev, cur, next) = (get(i - 1), get(i), get(i + 1));
            let t = P::new((next.x - prev.x) / 6.0, (next.y - prev.y) / 6.0);
            CurveNode { p: cur, c_in: P::new(cur.x - t.x, cur.y - t.y), c_out: P::new(cur.x + t.x, cur.y + t.y) }
        })
        .collect()
}

/// Drag of a curve point or handle. Moving a point carries its handles; moving
/// a handle turns the opposite one too (smooth curve) unless `corner` (Alt).
pub fn drag_curve(a: &mut Annotation, orig: &Annotation, h: Handle, p: P, corner: bool) {
    let px = 1.0;
    match h {
        Handle::Node(i) => {
            let i = i as usize;
            let (Some(o), Some(n)) = (orig.curve.get(i).copied(), a.curve.get_mut(i)) else { return };
            let d = P::new(p.x - o.p.x, p.y - o.p.y);
            *n = CurveNode { p, c_in: o.c_in.add(d), c_out: o.c_out.add(d) };
        }
        Handle::CtlIn(i) | Handle::CtlOut(i) => {
            let i = i as usize;
            let (Some(o), Some(n)) = (orig.curve.get(i).copied(), a.curve.get_mut(i)) else { return };
            let is_in = matches!(h, Handle::CtlIn(_));
            let (other_o, _) = if is_in { (o.c_out, o.c_in) } else { (o.c_in, o.c_out) };
            let v = P::new(p.x - n.p.x, p.y - n.p.y);
            let len_v = (v.x * v.x + v.y * v.y).sqrt();
            let other = if corner || len_v < 1e-4 {
                other_o
            } else {
                let keep = other_o.dist(n.p);
                P::new(n.p.x - v.x / len_v * keep, n.p.y - v.y / len_v * keep)
            };
            if is_in {
                n.c_in = p;
                n.c_out = other;
            } else {
                n.c_out = p;
                n.c_in = other;
            }
        }
        _ => return,
    }
    let _ = px;
    let pts = sample_curve(&a.curve, (a.style.width * 0.25).clamp(0.5, 3.0));
    if let Shape::Pen { points } | Shape::Highlighter { points } = &mut a.shape {
        *points = pts;
    }
}

/// Shift while rotating: the angle goes in 15° steps (rotation handle of boxes,
/// shapes and strokes; the free end of a line or arrow turns around the other end).
pub fn snap_angle_step(a: &mut Annotation, h: Handle) {
    let step = 15.0f32;
    match h {
        Handle::Rotate => {
            let mut r = (a.rotation / step).round() * step;
            if r > 180.0 {
                r -= 360.0;
            }
            if r <= -180.0 {
                r += 360.0;
            }
            a.rotation = r;
        }
        Handle::Start | Handle::End => {
            if let Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } = &mut a.shape {
                let (fixed, moving) = if h == Handle::Start { (*e, s) } else { (*s, e) };
                let (dx, dy) = (moving.x - fixed.x, moving.y - fixed.y);
                let len = (dx * dx + dy * dy).sqrt();
                if len > 0.0 {
                    let ang = (dy.atan2(dx).to_degrees() / step).round() * step;
                    let r = ang.to_radians();
                    *moving = P::new(fixed.x + len * r.cos(), fixed.y + len * r.sin());
                }
            }
        }
        _ => {}
    }
}

/// Applies a handle drag. `p` is the pointer in image coordinates, `orig` the
/// annotation as it was when the drag started. `keep_ratio` with Shift.
pub fn drag_handle(a: &mut Annotation, orig: &Annotation, h: Handle, p: P, keep_ratio: bool) {
    match h {
        Handle::Node(_) | Handle::CtlIn(_) | Handle::CtlOut(_) => drag_curve(a, orig, h, p, false),
        Handle::Start | Handle::End => {
            if let Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } = &mut a.shape {
                if h == Handle::Start { *s = p } else { *e = p }
            }
        }
        Handle::Tail => {
            if let Shape::Callout { tail, .. } | Shape::Magnifier { source: tail, .. } = &mut a.shape {
                *tail = p;
            }
        }
        Handle::Rotate => {
            let c = orig.frame().center();
            let ang = (p.y - c.y).atan2(p.x - c.x).to_degrees() + 90.0;
            let mut ang = ang;
            if keep_ratio {
                ang = (ang / 15.0).round() * 15.0;
            }
            a.rotation = ((ang % 360.0) + 360.0) % 360.0;
            if a.rotation > 180.0 {
                a.rotation -= 360.0;
            }
        }
        Handle::Corner(_) | Handle::Edge(_) => {
            let f = orig.frame();
            let rot = if orig.rotatable() { orig.rotation } else { 0.0 };
            let c = f.center();
            // Work in the object's unrotated frame.
            let lp = p.rotate_around(c, -rot);
            let (mut x0, mut y0, mut x1, mut y1) = (f.x, f.y, f.x + f.w, f.y + f.h);
            match h {
                Handle::Corner(0) => {
                    x0 = lp.x;
                    y0 = lp.y
                }
                Handle::Corner(1) => {
                    x1 = lp.x;
                    y0 = lp.y
                }
                Handle::Corner(2) => {
                    x1 = lp.x;
                    y1 = lp.y
                }
                Handle::Corner(3) => {
                    x0 = lp.x;
                    y1 = lp.y
                }
                Handle::Edge(0) => y0 = lp.y,
                Handle::Edge(1) => x1 = lp.x,
                Handle::Edge(2) => y1 = lp.y,
                Handle::Edge(3) => x0 = lp.x,
                _ => {}
            }
            if (keep_ratio || matches!(orig.shape, Shape::Marker { .. } | Shape::Magnifier { .. })) && matches!(h, Handle::Corner(_)) && f.w > 0.0 && f.h > 0.0 {
                let ratio = f.w / f.h;
                let nw = (x1 - x0).abs();
                let nh = (y1 - y0).abs();
                let (nw, nh) = if nw / ratio > nh { (nw, nw / ratio) } else { (nh * ratio, nh) };
                match h {
                    Handle::Corner(0) => {
                        x0 = x1 - nw.copysign(x1 - x0);
                        y0 = y1 - nh.copysign(y1 - y0)
                    }
                    Handle::Corner(1) => {
                        x1 = x0 + nw.copysign(x1 - x0);
                        y0 = y1 - nh.copysign(y1 - y0)
                    }
                    Handle::Corner(2) => {
                        x1 = x0 + nw.copysign(x1 - x0);
                        y1 = y0 + nh.copysign(y1 - y0)
                    }
                    _ => {
                        x0 = x1 - nw.copysign(x1 - x0);
                        y1 = y0 + nh.copysign(y1 - y0)
                    }
                }
            }
            let mut nr = R::from_points(P::new(x0, y0), P::new(x1, y1));
            nr.w = nr.w.max(2.0);
            nr.h = nr.h.max(2.0);
            if rot != 0.0 {
                // Keep the opposite side fixed in world space: shift so the anchor stays put.
                let anchor_local = match h {
                    Handle::Corner(i) => f.corners()[((i + 2) % 4) as usize],
                    Handle::Edge(0) => P::new(c.x, f.y + f.h),
                    Handle::Edge(1) => P::new(f.x, c.y),
                    Handle::Edge(2) => P::new(c.x, f.y),
                    _ => P::new(f.x + f.w, c.y),
                };
                let anchor_world = anchor_local.rotate_around(c, rot);
                let new_anchor_local = match h {
                    Handle::Corner(i) => nr.corners()[((i + 2) % 4) as usize],
                    Handle::Edge(0) => P::new(nr.center().x, nr.y + nr.h),
                    Handle::Edge(1) => P::new(nr.x, nr.center().y),
                    Handle::Edge(2) => P::new(nr.center().x, nr.y),
                    _ => P::new(nr.x + nr.w, nr.center().y),
                };
                let new_anchor_world = new_anchor_local.rotate_around(nr.center(), rot);
                let d = anchor_world.sub(new_anchor_world);
                nr.x += d.x;
                nr.y += d.y;
            }
            let mut tmp = orig.clone();
            tmp.set_frame(nr);
            a.shape = tmp.shape;
        }
    }
}

// ---------------------------------------------------------------------------
// Pen strokes: normalize (smooth the hand tremor) and vectorize
// ---------------------------------------------------------------------------

/// Evenly spaced points along a polyline (spacing in image pixels).
fn resample(points: &[P], spacing: f32) -> Vec<P> {
    if points.len() < 2 || spacing <= 0.0 {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    let mut carry = 0.0;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.dist(b);
        if len <= 1e-6 {
            continue;
        }
        let mut d = spacing - carry;
        while d <= len {
            let t = d / len;
            out.push(P::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            d += spacing;
        }
        carry = len - (d - spacing);
    }
    let last = *points.last().unwrap();
    if out.last().map(|l| l.dist(last) > spacing * 0.25).unwrap_or(true) {
        out.push(last);
    }
    out
}

/// Smooths a hand-drawn stroke: even spacing, then a few passes of a
/// moving average (the ends stay where they were drawn).
pub fn pen_normalize(points: &[P], px: f32) -> Vec<P> {
    if points.len() < 4 {
        return points.to_vec();
    }
    let mut pts = resample(points, (2.5 * px).max(0.5));
    let radius = 3usize;
    for _ in 0..3 {
        let src = pts.clone();
        let n = src.len();
        for i in 1..n.saturating_sub(1) {
            let r = radius.min(i).min(n - 1 - i);
            let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
            for j in (i - r)..=(i + r) {
                let w = 1.0 + r as f32 - (j as f32 - i as f32).abs();
                sx += src[j].x * w;
                sy += src[j].y * w;
                sw += w;
            }
            pts[i] = P::new(sx / sw, sy / sw);
        }
    }
    pts
}

fn rdp(points: &[P], eps: f32, out: &mut Vec<P>) {
    let n = points.len();
    if n < 3 {
        out.extend_from_slice(&points[..n.saturating_sub(1)]);
        return;
    }
    let (a, b) = (points[0], points[n - 1]);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = (dx * dx + dy * dy).sqrt();
    let (mut idx, mut best) = (0, -1.0f32);
    for (i, p) in points.iter().enumerate().take(n - 1).skip(1) {
        let d = if len < 1e-6 { p.dist(a) } else { ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / len };
        if d > best {
            best = d;
            idx = i;
        }
    }
    if best > eps {
        rdp(&points[..=idx], eps, out);
        rdp(&points[idx..], eps, out);
    } else {
        out.push(a);
    }
}

/// Turns a stroke into a clean vector curve: few control points (Douglas–Peucker)
/// joined by a smooth Catmull-Rom spline.
pub fn pen_vectorize(points: &[P], px: f32) -> Vec<P> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let smooth = pen_normalize(points, px);
    let mut ctrl = Vec::new();
    rdp(&smooth, (2.0 * px).max(0.5), &mut ctrl);
    ctrl.push(*smooth.last().unwrap());
    if ctrl.len() < 3 {
        return ctrl;
    }
    let n = ctrl.len();
    let get = |i: isize| ctrl[i.clamp(0, n as isize - 1) as usize];
    let mut out = Vec::new();
    for i in 0..(n - 1) as isize {
        let (p0, p1, p2, p3) = (get(i - 1), get(i), get(i + 1), get(i + 2));
        let steps = ((p1.dist(p2) / (3.0 * px).max(0.5)).ceil() as usize).clamp(2, 40);
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push(P::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y)));
        }
    }
    out.push(ctrl[n - 1]);
    out
}