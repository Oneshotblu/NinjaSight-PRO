//! Symbol library for the Shapes tool: architecture, industrial safety signs,
//! road signs, emergency signs and general icons. Each symbol is a plate (sign
//! shape) plus ink drawn with vector operations or a glyph of the Windows symbol
//! fonts, so it scales cleanly and can be recoloured (plate = fill colour,
//! border = border colour, symbol = text colour).

use crate::annot::P;
use crate::render::{color_paint, draw_text_fit, poly_path};
use tiny_skia::{FillRule, LineCap, LineJoin, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Plate {
    None,
    Circle,
    Square,
    Rounded,
    Triangle,
    TriangleDown,
    Octagon,
    Diamond,
}

/// Ink drawing operations in unit coordinates (0..1) of the plate's inner box.
pub enum Op {
    Fill(&'static [(f32, f32)]),
    /// Open polyline with a width (in units of the box side).
    Line(&'static [(f32, f32)], f32),
    Closed(&'static [(f32, f32)], f32),
    Dot(f32, f32, f32),
    Ring(f32, f32, f32, f32),
    /// Arc: centre, radius, start and end angle (degrees, clockwise from +x), width.
    Arc(f32, f32, f32, f32, f32, f32),
    /// Bold text fitted in a box [x0, y0, x1, y1].
    Text(&'static str, [f32; 4]),
    /// A glyph of the Windows symbol fonts fitted in a box.
    Glyph(&'static str, [f32; 4]),
}

pub struct SymbolDef {
    pub id: &'static str,
    pub label: &'static str,
    pub cat: &'static str,
    pub plate: Plate,
    /// Prohibition slash (in the border colour).
    pub slash: bool,
    pub fill: [u8; 4],
    pub border: Option<[u8; 4]>,
    pub ink: [u8; 4],
    pub ops: &'static [Op],
}

pub const CATEGORIES: [&str; 8] = ["Architecture", "Industrial safety", "Road signs", "Emergency", "Industry", "Packaging & handling", "Business & office", "Icons"];

const F: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const YEL: [u8; 4] = [255, 204, 0, 255];
const BLK: [u8; 4] = [20, 20, 20, 255];
const WHT: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [204, 16, 32, 255];
const BLU: [u8; 4] = [0, 90, 170, 255];
const GRN: [u8; 4] = [0, 140, 70, 255];
const NONE: [u8; 4] = [0, 0, 0, 0];
const DARK: [u8; 4] = [40, 44, 52, 255];

const ARROW_UP: &[(f32, f32)] = &[(0.5, 0.05), (0.88, 0.45), (0.63, 0.45), (0.63, 0.95), (0.37, 0.95), (0.37, 0.45), (0.12, 0.45)];
const ARROW_RIGHT: &[(f32, f32)] = &[(0.95, 0.5), (0.55, 0.88), (0.55, 0.63), (0.05, 0.63), (0.05, 0.37), (0.55, 0.37), (0.55, 0.12)];
const ARROW_LEFT: &[(f32, f32)] = &[(0.05, 0.5), (0.45, 0.88), (0.45, 0.63), (0.95, 0.63), (0.95, 0.37), (0.45, 0.37), (0.45, 0.12)];
const PLUS: &[(f32, f32)] = &[
    (0.36, 0.05), (0.64, 0.05), (0.64, 0.36), (0.95, 0.36), (0.95, 0.64), (0.64, 0.64), (0.64, 0.95), (0.36, 0.95), (0.36, 0.64), (0.05, 0.64), (0.05, 0.36), (0.36, 0.36),
];

macro_rules! sym {
    ($id:expr, $label:expr, $cat:expr, $plate:expr, $slash:expr, $fill:expr, $border:expr, $ink:expr, [$($op:expr),* $(,)?]) => {
        SymbolDef { id: $id, label: $label, cat: $cat, plate: $plate, slash: $slash, fill: $fill, border: $border, ink: $ink, ops: &[$($op),*] }
    };
}

const A: &str = "Architecture";
const I: &str = "Industrial safety";
const RD: &str = "Road signs";
const E: &str = "Emergency";
const G: &str = "Icons";
const IN: &str = "Industry";
const PK: &str = "Packaging & handling";
const BZ: &str = "Business & office";
/// Round plate of the industry icons.
const PLATE: [u8; 4] = [52, 58, 66, 255];
const INK2: [u8; 4] = [60, 60, 60, 255];

pub static SYMBOLS: &[SymbolDef] = &[
    // --- Architecture -------------------------------------------------------
    sym!("arch_north", "North arrow", A, Plate::None, false, NONE, None, BLK, [
        Op::Ring(0.5, 0.58, 0.36, 0.035),
        Op::Fill(&[(0.5, 0.24), (0.63, 0.82), (0.5, 0.7), (0.37, 0.82)]),
        Op::Text("N", [0.4, 0.0, 0.6, 0.18]),
    ]),
    sym!("arch_section", "Section mark", A, Plate::None, false, NONE, None, BLK, [
        Op::Ring(0.45, 0.5, 0.3, 0.035),
        Op::Line(&[(0.15, 0.5), (0.75, 0.5)], 0.025),
        Op::Fill(&[(0.75, 0.3), (0.98, 0.5), (0.75, 0.7)]),
        Op::Line(&[(0.0, 0.5), (0.15, 0.5)], 0.04),
        Op::Text("A", [0.36, 0.26, 0.54, 0.45]),
        Op::Text("1", [0.38, 0.55, 0.52, 0.74]),
    ]),
    sym!("arch_detail", "Detail mark", A, Plate::None, false, NONE, None, BLK, [
        Op::Ring(0.5, 0.5, 0.42, 0.035),
        Op::Line(&[(0.1, 0.5), (0.9, 0.5)], 0.025),
        Op::Text("3", [0.4, 0.17, 0.6, 0.44]),
        Op::Text("A-12", [0.25, 0.57, 0.75, 0.78]),
    ]),
    sym!("arch_level", "Level mark", A, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.05, 0.62), (0.98, 0.62)], 0.025),
        Op::Fill(&[(0.12, 0.38), (0.38, 0.38), (0.25, 0.62)]),
        Op::Text("+0.00", [0.42, 0.34, 0.98, 0.55]),
    ]),
    sym!("arch_door", "Door (swing)", A, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.0, 0.88), (0.15, 0.88)], 0.07),
        Op::Line(&[(0.85, 0.88), (1.0, 0.88)], 0.07),
        Op::Line(&[(0.15, 0.88), (0.15, 0.18)], 0.035),
        Op::Arc(0.15, 0.88, 0.7, -90.0, 0.0, 0.015),
    ]),
    sym!("arch_window", "Window", A, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.0, 0.3), (0.0, 0.7)], 0.07),
        Op::Line(&[(1.0, 0.3), (1.0, 0.7)], 0.07),
        Op::Line(&[(0.0, 0.38), (1.0, 0.38)], 0.025),
        Op::Line(&[(0.0, 0.62), (1.0, 0.62)], 0.025),
        Op::Line(&[(0.0, 0.5), (1.0, 0.5)], 0.015),
    ]),
    sym!("arch_stairs", "Stairs", A, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.2, 0.03), (0.8, 0.03), (0.8, 0.97), (0.2, 0.97)], 0.03),
        Op::Line(&[(0.2, 0.17), (0.8, 0.17)], 0.015),
        Op::Line(&[(0.2, 0.3), (0.8, 0.3)], 0.015),
        Op::Line(&[(0.2, 0.43), (0.8, 0.43)], 0.015),
        Op::Line(&[(0.2, 0.56), (0.8, 0.56)], 0.015),
        Op::Line(&[(0.2, 0.69), (0.8, 0.69)], 0.015),
        Op::Line(&[(0.2, 0.82), (0.8, 0.82)], 0.015),
        Op::Line(&[(0.5, 0.9), (0.5, 0.16)], 0.02),
        Op::Fill(&[(0.5, 0.07), (0.57, 0.2), (0.43, 0.2)]),
    ]),
    sym!("arch_column", "Column", A, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)], 0.04),
        Op::Line(&[(0.2, 0.2), (0.8, 0.8)], 0.025),
        Op::Line(&[(0.8, 0.2), (0.2, 0.8)], 0.025),
    ]),
    sym!("arch_grid", "Grid bubble", A, Plate::None, false, NONE, None, BLK, [
        Op::Ring(0.5, 0.35, 0.3, 0.035),
        Op::Text("A", [0.38, 0.2, 0.62, 0.5]),
        Op::Line(&[(0.5, 0.65), (0.5, 1.0)], 0.02),
    ]),
    sym!("arch_dimension", "Dimension line", A, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.05, 0.6), (0.95, 0.6)], 0.02),
        Op::Line(&[(0.05, 0.45), (0.05, 0.8)], 0.02),
        Op::Line(&[(0.95, 0.45), (0.95, 0.8)], 0.02),
        Op::Line(&[(0.0, 0.68), (0.1, 0.52)], 0.035),
        Op::Line(&[(0.9, 0.68), (1.0, 0.52)], 0.035),
        Op::Text("1200", [0.3, 0.33, 0.7, 0.53]),
    ]),
    sym!("arch_wc", "Toilets", A, Plate::Rounded, false, DARK, None, WHT, [Op::Glyph("🚻", F)]),
    sym!("arch_lift", "Lift", A, Plate::Rounded, false, DARK, None, WHT, [
        Op::Fill(&[(0.5, 0.05), (0.75, 0.4), (0.25, 0.4)]),
        Op::Fill(&[(0.5, 0.95), (0.75, 0.6), (0.25, 0.6)]),
    ]),
    // --- Industrial safety (ISO 7010 style) --------------------------------
    sym!("warn_general", "Warning", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Text("!", F)]),
    sym!("warn_electric", "Electricity hazard", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("⚡", F)]),
    sym!("warn_fire", "Flammable", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("🔥", F)]),
    sym!("warn_toxic", "Toxic", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("☠", F)]),
    sym!("warn_bio", "Biological hazard", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("☣", F)]),
    sym!("warn_radiation", "Radiation", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("☢", F)]),
    sym!("warn_hot", "Hot surface", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [Op::Glyph("♨", F)]),
    sym!("warn_laser", "Laser beam", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [
        Op::Dot(0.28, 0.55, 0.1),
        Op::Line(&[(0.38, 0.55), (1.0, 0.55)], 0.06),
        Op::Line(&[(0.28, 0.3), (0.28, 0.4)], 0.05),
        Op::Line(&[(0.28, 0.7), (0.28, 0.8)], 0.05),
        Op::Line(&[(0.05, 0.55), (0.14, 0.55)], 0.05),
        Op::Line(&[(0.12, 0.38), (0.18, 0.44)], 0.05),
        Op::Line(&[(0.12, 0.72), (0.18, 0.66)], 0.05),
    ]),
    sym!("warn_forklift", "Forklift trucks", I, Plate::Triangle, false, YEL, Some(BLK), BLK, [
        Op::Fill(&[(0.1, 0.45), (0.55, 0.45), (0.6, 0.75), (0.1, 0.75)]),
        Op::Fill(&[(0.2, 0.2), (0.45, 0.2), (0.45, 0.45), (0.2, 0.45)]),
        Op::Line(&[(0.7, 0.1), (0.7, 0.85), (0.98, 0.85)], 0.06),
        Op::Dot(0.22, 0.83, 0.1),
        Op::Dot(0.5, 0.83, 0.1),
    ]),
    sym!("mand_general", "Mandatory action", I, Plate::Circle, false, BLU, None, WHT, [Op::Text("!", F)]),
    sym!("mand_helmet", "Wear a safety helmet", I, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("⛑", F)]),
    sym!("mand_eye", "Wear eye protection", I, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("👓", F)]),
    sym!("mand_ear", "Wear ear protection", I, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("🎧", F)]),
    sym!("mand_boots", "Wear safety footwear", I, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("👢", F)]),
    sym!("mand_read", "Read the instructions", I, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("📖", F)]),
    sym!("proh_general", "Prohibited", I, Plate::Circle, true, WHT, Some(RED), BLK, []),
    sym!("proh_smoking", "No smoking", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("🚬", F)]),
    sym!("proh_flame", "No open flames", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("🔥", F)]),
    sym!("proh_people", "No access for pedestrians", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("🚶", F)]),
    sym!("proh_phone", "No mobile phones", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("📱", F)]),
    sym!("proh_touch", "Do not touch", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("✋", F)]),
    sym!("proh_water", "Do not extinguish with water", I, Plate::Circle, true, WHT, Some(RED), BLK, [Op::Glyph("💧", F)]),
    // --- Road signs ---------------------------------------------------------
    sym!("road_stop", "Stop", RD, Plate::Octagon, false, RED, Some(WHT), WHT, [Op::Text("STOP", [0.0, 0.25, 1.0, 0.75])]),
    sym!("road_giveway", "Give way", RD, Plate::TriangleDown, false, WHT, Some(RED), BLK, []),
    sym!("road_noentry", "No entry", RD, Plate::Circle, false, RED, None, WHT, [Op::Fill(&[(0.0, 0.38), (1.0, 0.38), (1.0, 0.62), (0.0, 0.62)])]),
    sym!("road_danger", "Danger", RD, Plate::Triangle, false, WHT, Some(RED), BLK, [Op::Text("!", F)]),
    sym!("road_speed", "Speed limit", RD, Plate::Circle, false, WHT, Some(RED), BLK, [Op::Text("50", [0.05, 0.15, 0.95, 0.85])]),
    sym!("road_noparking", "No parking", RD, Plate::Circle, true, BLU, Some(RED), WHT, []),
    sym!("road_parking", "Parking", RD, Plate::Rounded, false, BLU, Some(WHT), WHT, [Op::Text("P", F)]),
    sym!("road_pedestrian", "Pedestrians", RD, Plate::Triangle, false, WHT, Some(RED), BLK, [Op::Glyph("🚶", F)]),
    sym!("road_works", "Road works", RD, Plate::Triangle, false, WHT, Some(RED), BLK, [Op::Glyph("🚧", F)]),
    sym!("road_ahead", "Ahead only", RD, Plate::Circle, false, BLU, None, WHT, [Op::Fill(ARROW_UP)]),
    sym!("road_right", "Turn right", RD, Plate::Circle, false, BLU, None, WHT, [Op::Fill(ARROW_RIGHT)]),
    sym!("road_left", "Turn left", RD, Plate::Circle, false, BLU, None, WHT, [Op::Fill(ARROW_LEFT)]),
    sym!("road_roundabout", "Roundabout", RD, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("🔄", F)]),
    sym!("road_bicycle", "Cycle route", RD, Plate::Circle, false, BLU, None, WHT, [Op::Glyph("🚲", F)]),
    sym!("road_hospital", "Hospital", RD, Plate::Rounded, false, BLU, Some(WHT), WHT, [Op::Text("H", F)]),
    sym!("road_info", "Information point", RD, Plate::Rounded, false, BLU, Some(WHT), WHT, [Op::Text("i", F)]),
    // --- Emergency ----------------------------------------------------------
    sym!("em_exit", "Emergency exit", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("🏃", F)]),
    sym!("em_exit_right", "Exit this way", E, Plate::Square, false, GRN, None, WHT, [Op::Fill(ARROW_RIGHT)]),
    sym!("em_exit_left", "Exit this way (left)", E, Plate::Square, false, GRN, None, WHT, [Op::Fill(ARROW_LEFT)]),
    sym!("em_firstaid", "First aid", E, Plate::Square, false, GRN, None, WHT, [Op::Fill(PLUS)]),
    sym!("em_aed", "Defibrillator (AED)", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("♥", [0.1, 0.0, 0.9, 0.65]), Op::Text("AED", [0.15, 0.72, 0.85, 1.0])]),
    sym!("em_phone", "Emergency telephone", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("☎", F)]),
    sym!("em_assembly", "Assembly point", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("👥", F)]),
    sym!("em_eyewash", "Eye wash", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("👁", F)]),
    sym!("em_shower", "Safety shower", E, Plate::Square, false, GRN, None, WHT, [Op::Glyph("🚿", F)]),
    sym!("fire_extinguisher", "Fire extinguisher", E, Plate::Square, false, RED, None, WHT, [
        Op::Fill(&[(0.36, 0.3), (0.64, 0.3), (0.64, 0.97), (0.36, 0.97)]),
        Op::Fill(&[(0.43, 0.17), (0.57, 0.17), (0.57, 0.3), (0.43, 0.3)]),
        Op::Line(&[(0.57, 0.22), (0.8, 0.22), (0.86, 0.5)], 0.05),
        Op::Line(&[(0.38, 0.13), (0.64, 0.06)], 0.05),
    ]),
    sym!("fire_alarm", "Fire alarm", E, Plate::Square, false, RED, None, WHT, [Op::Glyph("🔔", F)]),
    sym!("fire_phone", "Fire emergency phone", E, Plate::Square, false, RED, None, WHT, [Op::Glyph("☎", F)]),
    sym!("fire_hose", "Fire hose", E, Plate::Square, false, RED, None, WHT, [
        Op::Ring(0.45, 0.5, 0.32, 0.08),
        Op::Ring(0.45, 0.5, 0.14, 0.06),
        Op::Line(&[(0.77, 0.5), (0.95, 0.5), (0.95, 0.95)], 0.06),
    ]),
    // --- Icons --------------------------------------------------------------
    sym!("ic_info", "Information", G, Plate::Circle, false, BLU, None, WHT, [Op::Text("i", F)]),
    sym!("ic_question", "Question", G, Plate::Circle, false, BLU, None, WHT, [Op::Text("?", F)]),
    sym!("ic_check", "Check", G, Plate::Circle, false, GRN, None, WHT, [Op::Line(&[(0.1, 0.55), (0.4, 0.85), (0.92, 0.2)], 0.13)]),
    sym!("ic_cross", "Cross", G, Plate::Circle, false, RED, None, WHT, [Op::Line(&[(0.15, 0.15), (0.85, 0.85)], 0.13), Op::Line(&[(0.85, 0.15), (0.15, 0.85)], 0.13)]),
    sym!("ic_warning", "Attention", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("⚠", F)]),
    sym!("ic_star", "Star", G, Plate::None, false, NONE, None, [255, 180, 0, 255], [Op::Glyph("★", F)]),
    sym!("ic_heart", "Heart", G, Plate::None, false, NONE, None, RED, [Op::Glyph("♥", F)]),
    sym!("ic_bulb", "Idea", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("💡", F)]),
    sym!("ic_gear", "Settings / gear", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("⚙", F)]),
    sym!("ic_wrench", "Maintenance", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🔧", F)]),
    sym!("ic_home", "Home", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🏠", F)]),
    sym!("ic_person", "Person", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("👤", F)]),
    sym!("ic_people", "People", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("👥", F)]),
    sym!("ic_phone", "Phone", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("☎", F)]),
    sym!("ic_mail", "Mail", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("✉", F)]),
    sym!("ic_pin", "Location", G, Plate::None, false, NONE, None, RED, [Op::Glyph("📍", F)]),
    sym!("ic_camera", "Camera", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("📷", F)]),
    sym!("ic_clock", "Clock", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🕒", F)]),
    sym!("ic_calendar", "Calendar", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("📅", F)]),
    sym!("ic_lock", "Locked", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🔒", F)]),
    sym!("ic_unlock", "Unlocked", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🔓", F)]),
    sym!("ic_search", "Search / inspect", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🔍", F)]),
    sym!("ic_doc", "Document", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("📄", F)]),
    sym!("ic_folder", "Folder", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("📁", F)]),
    sym!("ic_flag", "Flag", G, Plate::None, false, NONE, None, RED, [Op::Glyph("⚑", F)]),
    sym!("ic_thumbup", "Approved", G, Plate::None, false, NONE, None, GRN, [Op::Glyph("👍", F)]),
    sym!("ic_thumbdown", "Rejected", G, Plate::None, false, NONE, None, RED, [Op::Glyph("👎", F)]),
    sym!("ic_recycle", "Recycle", G, Plate::None, false, NONE, None, GRN, [Op::Glyph("♻", F)]),
    sym!("ic_trash", "Waste bin", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🗑", F)]),
    sym!("ic_battery", "Battery", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🔋", F)]),
    sym!("ic_power", "Electric power", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("⚡", F)]),
    sym!("ic_water", "Water", G, Plate::None, false, NONE, None, BLU, [Op::Glyph("💧", F)]),
    sym!("ic_sun", "Sun", G, Plate::None, false, NONE, None, [255, 170, 0, 255], [Op::Glyph("☀", F)]),
    sym!("ic_snow", "Cold / frost", G, Plate::None, false, NONE, None, BLU, [Op::Glyph("❄", F)]),
    sym!("ic_truck", "Truck", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🚚", F)]),
    sym!("ic_car", "Car", G, Plate::None, false, NONE, None, DARK, [Op::Glyph("🚗", F)]),
    sym!("ic_wheelchair", "Accessible", G, Plate::Rounded, false, BLU, None, WHT, [Op::Glyph("♿", F)]),
    // --- Industry (round plates) -------------------------------------------
    sym!("in_wrench_gear", "Maintenance (wrench and gear)", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🔧", [0.0, 0.0, 0.72, 0.72]), Op::Glyph("⚙", [0.48, 0.48, 1.0, 1.0])]),
    sym!("in_tools", "Tools", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⚒", F)]),
    sym!("in_bearing", "Bearing", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Ring(0.5, 0.5, 0.45, 0.08),
        Op::Ring(0.5, 0.5, 0.17, 0.08),
        Op::Dot(0.81, 0.5, 0.075), Op::Dot(0.719, 0.719, 0.075), Op::Dot(0.5, 0.81, 0.075), Op::Dot(0.281, 0.719, 0.075),
        Op::Dot(0.19, 0.5, 0.075), Op::Dot(0.281, 0.281, 0.075), Op::Dot(0.5, 0.19, 0.075), Op::Dot(0.719, 0.281, 0.075),
    ]),
    sym!("in_gears", "Gears", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⚙", [0.0, 0.32, 0.62, 0.94]), Op::Glyph("⚙", [0.46, 0.04, 0.96, 0.54])]),
    sym!("in_plug", "Plug / power", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🔌", F)]),
    sym!("in_battery", "Battery / charge", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Closed(&[(0.3, 0.14), (0.7, 0.14), (0.7, 0.95), (0.3, 0.95)], 0.07),
        Op::Fill(&[(0.42, 0.04), (0.58, 0.04), (0.58, 0.14), (0.42, 0.14)]),
        Op::Fill(&[(0.56, 0.25), (0.4, 0.58), (0.52, 0.58), (0.44, 0.85), (0.62, 0.48), (0.5, 0.48)]),
    ]),
    sym!("in_chip", "Electronics / chip", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.27, 0.27), (0.73, 0.27), (0.73, 0.73), (0.27, 0.73)]),
        Op::Line(&[(0.08, 0.36), (0.27, 0.36)], 0.05), Op::Line(&[(0.08, 0.5), (0.27, 0.5)], 0.05), Op::Line(&[(0.08, 0.64), (0.27, 0.64)], 0.05),
        Op::Line(&[(0.73, 0.36), (0.92, 0.36)], 0.05), Op::Line(&[(0.73, 0.5), (0.92, 0.5)], 0.05), Op::Line(&[(0.73, 0.64), (0.92, 0.64)], 0.05),
        Op::Line(&[(0.36, 0.08), (0.36, 0.27)], 0.05), Op::Line(&[(0.5, 0.08), (0.5, 0.27)], 0.05), Op::Line(&[(0.64, 0.08), (0.64, 0.27)], 0.05),
        Op::Line(&[(0.36, 0.73), (0.36, 0.92)], 0.05), Op::Line(&[(0.5, 0.73), (0.5, 0.92)], 0.05), Op::Line(&[(0.64, 0.73), (0.64, 0.92)], 0.05),
    ]),
    sym!("in_ev", "Electric vehicle", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🚗", [0.22, 0.25, 1.0, 0.95]), Op::Glyph("⚡", [0.0, 0.0, 0.32, 0.45])]),
    sym!("in_factory", "Factory", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🏭", F)]),
    sym!("in_crane", "Construction crane", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Line(&[(0.3, 0.95), (0.3, 0.1)], 0.07),
        Op::Line(&[(0.08, 0.15), (0.95, 0.15)], 0.06),
        Op::Line(&[(0.3, 0.1), (0.15, 0.15)], 0.04),
        Op::Line(&[(0.8, 0.15), (0.8, 0.5)], 0.025),
        Op::Fill(&[(0.7, 0.5), (0.9, 0.5), (0.9, 0.66), (0.7, 0.66)]),
        Op::Fill(&[(0.18, 0.88), (0.42, 0.88), (0.42, 0.96), (0.18, 0.96)]),
    ]),
    sym!("in_powerplant", "Power plant", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.28, 0.95), (0.35, 0.6), (0.31, 0.38), (0.69, 0.38), (0.65, 0.6), (0.72, 0.95)]),
        Op::Dot(0.44, 0.24, 0.08), Op::Dot(0.58, 0.16, 0.07), Op::Dot(0.68, 0.08, 0.05),
    ]),
    sym!("in_funnel", "Filter / funnel", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.08, 0.15), (0.92, 0.15), (0.58, 0.55), (0.58, 0.92), (0.42, 0.92), (0.42, 0.55)]),
    ]),
    sym!("in_cone", "Traffic cone", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.45, 0.06), (0.55, 0.06), (0.6, 0.28), (0.4, 0.28)]),
        Op::Fill(&[(0.37, 0.38), (0.63, 0.38), (0.68, 0.6), (0.32, 0.6)]),
        Op::Fill(&[(0.29, 0.7), (0.71, 0.7), (0.74, 0.8), (0.26, 0.8)]),
        Op::Fill(&[(0.1, 0.85), (0.9, 0.85), (0.9, 0.94), (0.1, 0.94)]),
    ]),
    sym!("in_forklift", "Forklift", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.08, 0.45), (0.55, 0.45), (0.6, 0.75), (0.08, 0.75)]),
        Op::Closed(&[(0.18, 0.18), (0.45, 0.18), (0.45, 0.45), (0.18, 0.45)], 0.05),
        Op::Line(&[(0.7, 0.08), (0.7, 0.86), (0.98, 0.86)], 0.06),
        Op::Dot(0.22, 0.84, 0.1), Op::Dot(0.5, 0.84, 0.1),
    ]),
    sym!("in_magnet", "Magnet", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Arc(0.5, 0.48, 0.27, 180.0, 360.0, 0.15),
        Op::Line(&[(0.23, 0.48), (0.23, 0.72)], 0.15),
        Op::Line(&[(0.77, 0.48), (0.77, 0.72)], 0.15),
        Op::Fill(&[(0.155, 0.78), (0.305, 0.78), (0.305, 0.92), (0.155, 0.92)]),
        Op::Fill(&[(0.695, 0.78), (0.845, 0.78), (0.845, 0.92), (0.695, 0.92)]),
    ]),
    sym!("in_bricks", "Bricks / masonry", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.06, 0.24), (0.48, 0.24), (0.48, 0.41), (0.06, 0.41)]),
        Op::Fill(&[(0.52, 0.24), (0.94, 0.24), (0.94, 0.41), (0.52, 0.41)]),
        Op::Fill(&[(0.06, 0.45), (0.26, 0.45), (0.26, 0.62), (0.06, 0.62)]),
        Op::Fill(&[(0.3, 0.45), (0.7, 0.45), (0.7, 0.62), (0.3, 0.62)]),
        Op::Fill(&[(0.74, 0.45), (0.94, 0.45), (0.94, 0.62), (0.74, 0.62)]),
        Op::Fill(&[(0.06, 0.66), (0.48, 0.66), (0.48, 0.83), (0.06, 0.83)]),
        Op::Fill(&[(0.52, 0.66), (0.94, 0.66), (0.94, 0.83), (0.52, 0.83)]),
    ]),
    sym!("in_drill", "Jackhammer / drill", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.28, 0.06), (0.72, 0.06), (0.72, 0.2), (0.6, 0.2), (0.6, 0.56), (0.4, 0.56), (0.4, 0.2), (0.28, 0.2)]),
        Op::Fill(&[(0.42, 0.56), (0.58, 0.56), (0.55, 0.74), (0.45, 0.74)]),
        Op::Line(&[(0.5, 0.74), (0.5, 0.96)], 0.04),
    ]),
    sym!("in_hook", "Crane hook", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.42, 0.04), (0.7, 0.04), (0.7, 0.22), (0.42, 0.22)]),
        Op::Line(&[(0.56, 0.22), (0.56, 0.64)], 0.08),
        Op::Arc(0.4, 0.64, 0.16, 0.0, 180.0, 0.08),
        Op::Line(&[(0.24, 0.64), (0.24, 0.52)], 0.08),
        Op::Fill(&[(0.18, 0.54), (0.24, 0.44), (0.3, 0.54)]),
    ]),
    sym!("in_chain", "Chain", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⛓", F)]),
    sym!("in_fan", "Fan / ventilation", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Closed(&[(0.05, 0.05), (0.95, 0.05), (0.95, 0.95), (0.05, 0.95)], 0.05),
        Op::Fill(&[(0.5, 0.5), (0.42, 0.14), (0.64, 0.18)]),
        Op::Fill(&[(0.5, 0.5), (0.86, 0.42), (0.82, 0.64)]),
        Op::Fill(&[(0.5, 0.5), (0.58, 0.86), (0.36, 0.82)]),
        Op::Fill(&[(0.5, 0.5), (0.14, 0.58), (0.18, 0.36)]),
        Op::Dot(0.5, 0.5, 0.08),
    ]),
    sym!("in_robot", "Robot arm", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Fill(&[(0.12, 0.86), (0.52, 0.86), (0.52, 0.96), (0.12, 0.96)]),
        Op::Line(&[(0.32, 0.86), (0.32, 0.52), (0.64, 0.26), (0.84, 0.42)], 0.08),
        Op::Dot(0.32, 0.52, 0.08), Op::Dot(0.64, 0.26, 0.08),
        Op::Line(&[(0.84, 0.42), (0.96, 0.34)], 0.05), Op::Line(&[(0.84, 0.42), (0.92, 0.54)], 0.05),
    ]),
    sym!("in_worker", "Workers", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("👷", F)]),
    sym!("in_helmet_gear", "Safety engineering", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⛑", [0.1, 0.0, 0.9, 0.58]), Op::Glyph("⚙", [0.25, 0.52, 0.75, 1.0])]),
    sym!("in_barrel", "Barrel / drum", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🛢", F)]),
    sym!("in_fuel", "Fuel pump", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⛽", F)]),
    sym!("in_truck", "Lorry", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🚛", F)]),
    sym!("in_wind", "Wind turbine", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Line(&[(0.5, 0.42), (0.5, 0.97)], 0.06),
        Op::Fill(&[(0.5, 0.38), (0.46, 0.36), (0.5, 0.0), (0.54, 0.36)]),
        Op::Fill(&[(0.5, 0.38), (0.54, 0.42), (0.85, 0.6), (0.5, 0.45)]),
        Op::Fill(&[(0.5, 0.38), (0.5, 0.45), (0.15, 0.6), (0.46, 0.42)]),
        Op::Dot(0.5, 0.4, 0.05),
    ]),
    sym!("in_container", "Container", IN, Plate::Circle, false, PLATE, None, WHT, [
        Op::Closed(&[(0.08, 0.38), (0.92, 0.38), (0.92, 0.86), (0.08, 0.86)], 0.05),
        Op::Line(&[(0.26, 0.44), (0.26, 0.8)], 0.035), Op::Line(&[(0.42, 0.44), (0.42, 0.8)], 0.035),
        Op::Line(&[(0.58, 0.44), (0.58, 0.8)], 0.035), Op::Line(&[(0.74, 0.44), (0.74, 0.8)], 0.035),
        Op::Line(&[(0.5, 0.06), (0.14, 0.38)], 0.025), Op::Line(&[(0.5, 0.06), (0.86, 0.38)], 0.025),
    ]),
    sym!("in_drawing", "Technical drawing", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("📐", F)]),
    sym!("in_lab", "Laboratory", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("⚗", F)]),
    sym!("in_bolt", "Nut and bolt", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("🔩", F)]),
    sym!("in_bulb", "Lighting", IN, Plate::Circle, false, PLATE, None, WHT, [Op::Glyph("💡", F)]),
    // --- Packaging & handling (ISO 780 style) -------------------------------
    sym!("pk_box", "Package", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.12, 0.32), (0.48, 0.47), (0.48, 0.93), (0.12, 0.78)]),
        Op::Fill(&[(0.52, 0.47), (0.88, 0.32), (0.88, 0.78), (0.52, 0.93)]),
        Op::Fill(&[(0.12, 0.27), (0.5, 0.11), (0.88, 0.27), (0.5, 0.43)]),
    ]),
    sym!("pk_box_outline", "Box", PK, Plate::None, false, NONE, None, INK2, [
        Op::Closed(&[(0.12, 0.3), (0.5, 0.45), (0.5, 0.92), (0.12, 0.77)], 0.04),
        Op::Closed(&[(0.5, 0.45), (0.88, 0.3), (0.88, 0.77), (0.5, 0.92)], 0.04),
        Op::Closed(&[(0.12, 0.3), (0.5, 0.15), (0.88, 0.3), (0.5, 0.45)], 0.04),
        Op::Line(&[(0.3, 0.22), (0.68, 0.38)], 0.06),
    ]),
    sym!("pk_open", "Open box", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.15, 0.42), (0.85, 0.42), (0.85, 0.92), (0.15, 0.92)]),
        Op::Fill(&[(0.15, 0.38), (0.02, 0.16), (0.33, 0.16), (0.46, 0.38)]),
        Op::Fill(&[(0.54, 0.38), (0.67, 0.16), (0.98, 0.16), (0.85, 0.38)]),
    ]),
    sym!("pk_sealed", "Sealed carton", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.1, 0.12), (0.42, 0.12), (0.42, 0.3), (0.58, 0.3), (0.58, 0.12), (0.9, 0.12), (0.9, 0.9), (0.1, 0.9)]),
    ]),
    sym!("pk_crate", "Wooden crate", PK, Plate::None, false, NONE, None, INK2, [
        Op::Closed(&[(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9)], 0.09),
        Op::Line(&[(0.16, 0.84), (0.84, 0.16)], 0.05),
        Op::Dot(0.16, 0.16, 0.035), Op::Dot(0.84, 0.16, 0.035), Op::Dot(0.16, 0.84, 0.035), Op::Dot(0.84, 0.84, 0.035),
    ]),
    sym!("pk_pallet", "Pallet / stacked boards", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.05, 0.2), (0.95, 0.2), (0.95, 0.34), (0.05, 0.34)]),
        Op::Fill(&[(0.05, 0.43), (0.95, 0.43), (0.95, 0.57), (0.05, 0.57)]),
        Op::Fill(&[(0.05, 0.66), (0.95, 0.66), (0.95, 0.8), (0.05, 0.8)]),
    ]),
    sym!("pk_up", "This way up", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.3, 0.06), (0.47, 0.32), (0.37, 0.32), (0.37, 0.74), (0.23, 0.74), (0.23, 0.32), (0.13, 0.32)]),
        Op::Fill(&[(0.7, 0.06), (0.87, 0.32), (0.77, 0.32), (0.77, 0.74), (0.63, 0.74), (0.63, 0.32), (0.53, 0.32)]),
        Op::Line(&[(0.08, 0.86), (0.92, 0.86)], 0.06),
    ]),
    sym!("pk_fragile", "Fragile", PK, Plate::None, false, NONE, None, INK2, [
        Op::Closed(&[(0.24, 0.06), (0.76, 0.06), (0.73, 0.38), (0.6, 0.53), (0.4, 0.53), (0.27, 0.38)], 0.05),
        Op::Line(&[(0.53, 0.08), (0.45, 0.22), (0.56, 0.28), (0.47, 0.44)], 0.04),
        Op::Line(&[(0.5, 0.53), (0.5, 0.86)], 0.05),
        Op::Line(&[(0.3, 0.9), (0.7, 0.9)], 0.06),
    ]),
    sym!("pk_dry", "Keep dry", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("☂", F)]),
    sym!("pk_cold", "Keep cold", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("❄", F)]),
    sym!("pk_heat", "Keep away from heat", PK, Plate::None, false, NONE, None, INK2, [
        Op::Glyph("☀", [0.18, 0.0, 0.82, 0.52]),
        Op::Closed(&[(0.18, 0.6), (0.82, 0.6), (0.82, 0.96), (0.18, 0.96)], 0.05),
    ]),
    sym!("pk_nostack", "Do not stack", PK, Plate::None, false, NONE, None, INK2, [
        Op::Fill(&[(0.28, 0.55), (0.72, 0.55), (0.72, 0.95), (0.28, 0.95)]),
        Op::Closed(&[(0.28, 0.06), (0.72, 0.06), (0.72, 0.44), (0.28, 0.44)], 0.04),
        Op::Line(&[(0.16, 0.02), (0.84, 0.48)], 0.06),
        Op::Line(&[(0.84, 0.02), (0.16, 0.48)], 0.06),
    ]),
    sym!("pk_stack", "Stacking limit", PK, Plate::None, false, NONE, None, INK2, [
        Op::Line(&[(0.1, 0.08), (0.9, 0.08)], 0.06),
        Op::Fill(&[(0.28, 0.16), (0.72, 0.16), (0.72, 0.4), (0.28, 0.4)]),
        Op::Fill(&[(0.28, 0.44), (0.72, 0.44), (0.72, 0.68), (0.28, 0.68)]),
        Op::Fill(&[(0.28, 0.72), (0.72, 0.72), (0.72, 0.96), (0.28, 0.96)]),
    ]),
    sym!("pk_nohooks", "Do not use hooks", PK, Plate::None, false, NONE, None, INK2, [
        Op::Line(&[(0.58, 0.06), (0.58, 0.6)], 0.08),
        Op::Arc(0.4, 0.6, 0.18, 0.0, 180.0, 0.08),
        Op::Line(&[(0.22, 0.6), (0.22, 0.46)], 0.08),
        Op::Line(&[(0.1, 0.1), (0.9, 0.9)], 0.05),
        Op::Line(&[(0.9, 0.1), (0.1, 0.9)], 0.05),
    ]),
    sym!("pk_gravity", "Centre of gravity", PK, Plate::None, false, NONE, None, INK2, [
        Op::Ring(0.5, 0.5, 0.36, 0.05),
        Op::Fill(&[(0.5, 0.5), (0.5, 0.14), (0.36, 0.17), (0.25, 0.25), (0.17, 0.36), (0.14, 0.5)]),
        Op::Fill(&[(0.5, 0.5), (0.5, 0.86), (0.64, 0.83), (0.75, 0.75), (0.83, 0.64), (0.86, 0.5)]),
        Op::Line(&[(0.02, 0.5), (0.98, 0.5)], 0.03),
        Op::Line(&[(0.5, 0.02), (0.5, 0.98)], 0.03),
    ]),
    sym!("pk_harmful", "Harmful (X)", PK, Plate::Diamond, false, INK2, None, WHT, [
        Op::Line(&[(0.15, 0.15), (0.85, 0.85)], 0.2),
        Op::Line(&[(0.85, 0.15), (0.15, 0.85)], 0.2),
    ]),
    sym!("pk_liquid", "Liquid", PK, Plate::None, false, NONE, None, INK2, [
        Op::Glyph("💧", [0.1, 0.0, 0.3, 0.3]), Op::Glyph("💧", [0.4, 0.0, 0.6, 0.3]), Op::Glyph("💧", [0.7, 0.0, 0.9, 0.3]),
        Op::Glyph("💧", [0.25, 0.35, 0.45, 0.65]), Op::Glyph("💧", [0.55, 0.35, 0.75, 0.65]),
        Op::Glyph("💧", [0.4, 0.7, 0.6, 1.0]),
    ]),
    sym!("pk_flammable", "Flammable", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("🔥", F)]),
    sym!("pk_recycle", "Recyclable", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("♻", F)]),
    sym!("pk_gift", "Gift", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("🎁", F)]),
    sym!("pk_ce", "CE mark", PK, Plate::None, false, NONE, None, INK2, [Op::Text("CE", F)]),
    sym!("pk_warning", "Caution", PK, Plate::None, false, NONE, None, INK2, [Op::Glyph("⚠", F)]),
    // --- Business & office --------------------------------------------------
    sym!("bz_briefcase", "Briefcase", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("💼", F)]),
    sym!("bz_chart_up", "Growth chart", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Fill(&[(0.1, 0.7), (0.26, 0.7), (0.26, 0.92), (0.1, 0.92)]),
        Op::Fill(&[(0.32, 0.56), (0.48, 0.56), (0.48, 0.92), (0.32, 0.92)]),
        Op::Fill(&[(0.54, 0.42), (0.7, 0.42), (0.7, 0.92), (0.54, 0.92)]),
        Op::Fill(&[(0.76, 0.28), (0.92, 0.28), (0.92, 0.92), (0.76, 0.92)]),
        Op::Line(&[(0.1, 0.5), (0.4, 0.3), (0.58, 0.36), (0.86, 0.1)], 0.04),
        Op::Fill(&[(0.94, 0.04), (0.92, 0.22), (0.78, 0.1)]),
    ]),
    sym!("bz_bars", "Bar chart", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.06, 0.04), (0.06, 0.94), (0.96, 0.94)], 0.04),
        Op::Fill(&[(0.18, 0.55), (0.32, 0.55), (0.32, 0.88), (0.18, 0.88)]),
        Op::Fill(&[(0.42, 0.2), (0.56, 0.2), (0.56, 0.88), (0.42, 0.88)]),
        Op::Fill(&[(0.66, 0.4), (0.8, 0.4), (0.8, 0.88), (0.66, 0.88)]),
    ]),
    sym!("bz_clipboard", "Clipboard / checklist", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("📋", F)]),
    sym!("bz_doc_check", "Approved document", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.18, 0.05), (0.66, 0.05), (0.82, 0.21), (0.82, 0.95), (0.18, 0.95)], 0.05),
        Op::Line(&[(0.3, 0.3), (0.6, 0.3)], 0.04), Op::Line(&[(0.3, 0.42), (0.7, 0.42)], 0.04),
        Op::Line(&[(0.32, 0.68), (0.45, 0.8), (0.7, 0.55)], 0.07),
    ]),
    sym!("bz_cart", "Shopping cart", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Line(&[(0.03, 0.14), (0.18, 0.14), (0.32, 0.66), (0.84, 0.66)], 0.05),
        Op::Fill(&[(0.22, 0.24), (0.95, 0.24), (0.86, 0.56), (0.3, 0.56)]),
        Op::Dot(0.38, 0.83, 0.07), Op::Dot(0.78, 0.83, 0.07),
    ]),
    sym!("bz_bag", "Shopping bag", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Fill(&[(0.16, 0.36), (0.84, 0.36), (0.9, 0.94), (0.1, 0.94)]),
        Op::Arc(0.5, 0.36, 0.18, 180.0, 360.0, 0.05),
    ]),
    sym!("bz_bank", "Bank / institution", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Fill(&[(0.5, 0.04), (0.95, 0.26), (0.05, 0.26)]),
        Op::Fill(&[(0.14, 0.32), (0.24, 0.32), (0.24, 0.8), (0.14, 0.8)]),
        Op::Fill(&[(0.34, 0.32), (0.44, 0.32), (0.44, 0.8), (0.34, 0.8)]),
        Op::Fill(&[(0.56, 0.32), (0.66, 0.32), (0.66, 0.8), (0.56, 0.8)]),
        Op::Fill(&[(0.76, 0.32), (0.86, 0.32), (0.86, 0.8), (0.76, 0.8)]),
        Op::Fill(&[(0.05, 0.85), (0.95, 0.85), (0.95, 0.95), (0.05, 0.95)]),
    ]),
    sym!("bz_office", "Office building", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("🏢", F)]),
    sym!("bz_alarm", "Alarm clock / deadline", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("⏰", F)]),
    sym!("bz_meter", "Speed / performance", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Arc(0.5, 0.66, 0.42, 180.0, 360.0, 0.07),
        Op::Line(&[(0.5, 0.66), (0.74, 0.36)], 0.06),
        Op::Dot(0.5, 0.66, 0.07),
        Op::Line(&[(0.12, 0.66), (0.22, 0.66)], 0.04), Op::Line(&[(0.78, 0.66), (0.88, 0.66)], 0.04), Op::Line(&[(0.5, 0.28), (0.5, 0.36)], 0.04),
    ]),
    sym!("bz_desktop", "Computer", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.06, 0.1), (0.94, 0.1), (0.94, 0.7), (0.06, 0.7)], 0.06),
        Op::Line(&[(0.5, 0.7), (0.5, 0.86)], 0.07),
        Op::Line(&[(0.3, 0.9), (0.7, 0.9)], 0.07),
    ]),
    sym!("bz_laptop", "Laptop", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.16, 0.18), (0.84, 0.18), (0.84, 0.66), (0.16, 0.66)], 0.06),
        Op::Fill(&[(0.04, 0.72), (0.96, 0.72), (0.9, 0.84), (0.1, 0.84)]),
    ]),
    sym!("bz_tablet", "Tablet / smartphone", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.26, 0.06), (0.74, 0.06), (0.74, 0.94), (0.26, 0.94)], 0.07),
        Op::Dot(0.5, 0.84, 0.035),
    ]),
    sym!("bz_presentation", "Presentation", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.08, 0.08), (0.92, 0.08), (0.92, 0.62), (0.08, 0.62)], 0.05),
        Op::Line(&[(0.18, 0.52), (0.38, 0.36), (0.52, 0.44), (0.8, 0.2)], 0.045),
        Op::Line(&[(0.5, 0.62), (0.5, 0.8)], 0.05),
        Op::Line(&[(0.5, 0.8), (0.3, 0.96)], 0.05),
        Op::Line(&[(0.5, 0.8), (0.7, 0.96)], 0.05),
    ]),
    sym!("bz_calculator", "Calculator", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.22, 0.04), (0.78, 0.04), (0.78, 0.96), (0.22, 0.96)], 0.05),
        Op::Fill(&[(0.3, 0.12), (0.7, 0.12), (0.7, 0.3), (0.3, 0.3)]),
        Op::Dot(0.36, 0.45, 0.05), Op::Dot(0.5, 0.45, 0.05), Op::Dot(0.64, 0.45, 0.05),
        Op::Dot(0.36, 0.62, 0.05), Op::Dot(0.5, 0.62, 0.05), Op::Dot(0.64, 0.62, 0.05),
        Op::Dot(0.36, 0.79, 0.05), Op::Dot(0.5, 0.79, 0.05), Op::Dot(0.64, 0.79, 0.05),
    ]),
    sym!("bz_table", "Table / spreadsheet", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.08, 0.1), (0.92, 0.1), (0.92, 0.9), (0.08, 0.9)], 0.05),
        Op::Fill(&[(0.08, 0.1), (0.92, 0.1), (0.92, 0.28), (0.08, 0.28)]),
        Op::Line(&[(0.08, 0.48), (0.92, 0.48)], 0.03), Op::Line(&[(0.08, 0.69), (0.92, 0.69)], 0.03),
        Op::Line(&[(0.36, 0.28), (0.36, 0.9)], 0.03), Op::Line(&[(0.64, 0.28), (0.64, 0.9)], 0.03),
    ]),
    sym!("bz_window", "Web page / window", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.06, 0.12), (0.94, 0.12), (0.94, 0.88), (0.06, 0.88)], 0.05),
        Op::Line(&[(0.06, 0.28), (0.94, 0.28)], 0.04),
        Op::Dot(0.14, 0.2, 0.03), Op::Dot(0.22, 0.2, 0.03), Op::Dot(0.3, 0.2, 0.03),
        Op::Line(&[(0.18, 0.44), (0.82, 0.44)], 0.04), Op::Line(&[(0.18, 0.58), (0.82, 0.58)], 0.04), Op::Line(&[(0.18, 0.72), (0.6, 0.72)], 0.04),
    ]),
    sym!("bz_wifi", "Wi-Fi", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Dot(0.5, 0.86, 0.08),
        Op::Arc(0.5, 0.86, 0.24, 225.0, 315.0, 0.08),
        Op::Arc(0.5, 0.86, 0.44, 225.0, 315.0, 0.08),
        Op::Arc(0.5, 0.86, 0.64, 228.0, 312.0, 0.08),
    ]),
    sym!("bz_cloud", "Cloud", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("☁", F)]),
    sym!("bz_printer", "Printer", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.26, 0.06), (0.74, 0.06), (0.74, 0.3), (0.26, 0.3)], 0.05),
        Op::Fill(&[(0.06, 0.34), (0.94, 0.34), (0.94, 0.72), (0.06, 0.72)]),
        Op::Closed(&[(0.26, 0.6), (0.74, 0.6), (0.74, 0.94), (0.26, 0.94)], 0.05),
    ]),
    sym!("bz_key", "Key / access", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("🔑", F)]),
    sym!("bz_chat", "Message / comment", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Fill(&[(0.06, 0.12), (0.94, 0.12), (0.94, 0.68), (0.42, 0.68), (0.2, 0.9), (0.24, 0.68), (0.06, 0.68)]),
    ]),
    sym!("bz_headset", "Support / call centre", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("🎧", F)]),
    sym!("bz_manager", "Manager", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Dot(0.5, 0.26, 0.18),
        Op::Fill(&[(0.14, 0.95), (0.18, 0.62), (0.32, 0.5), (0.68, 0.5), (0.82, 0.62), (0.86, 0.95)]),
    ]),
    sym!("bz_meeting", "Meeting / team", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Dot(0.22, 0.32, 0.11), Op::Dot(0.5, 0.26, 0.13), Op::Dot(0.78, 0.32, 0.11),
        Op::Fill(&[(0.04, 0.82), (0.08, 0.56), (0.36, 0.56), (0.38, 0.82)]),
        Op::Fill(&[(0.62, 0.82), (0.64, 0.56), (0.92, 0.56), (0.96, 0.82)]),
        Op::Fill(&[(0.3, 0.9), (0.33, 0.5), (0.67, 0.5), (0.7, 0.9)]),
    ]),
    sym!("bz_idea", "Idea", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Glyph("💡", [0.2, 0.18, 0.8, 1.0]),
        Op::Line(&[(0.5, 0.0), (0.5, 0.1)], 0.04), Op::Line(&[(0.16, 0.12), (0.22, 0.2)], 0.04), Op::Line(&[(0.84, 0.12), (0.78, 0.2)], 0.04),
        Op::Line(&[(0.04, 0.38), (0.14, 0.4)], 0.04), Op::Line(&[(0.96, 0.38), (0.86, 0.4)], 0.04),
    ]),
    sym!("bz_trophy", "Award / goal reached", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("🏆", F)]),
    sym!("bz_target", "Target / objective", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("🎯", F)]),
    sym!("bz_money", "Money", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("💰", F)]),
    sym!("bz_card", "Payment card", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Closed(&[(0.04, 0.2), (0.96, 0.2), (0.96, 0.8), (0.04, 0.8)], 0.05),
        Op::Fill(&[(0.04, 0.32), (0.96, 0.32), (0.96, 0.44), (0.04, 0.44)]),
        Op::Line(&[(0.14, 0.66), (0.4, 0.66)], 0.05),
    ]),
    sym!("bz_ruler", "Measure", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("📏", F)]),
    sym!("bz_pin", "Pinned note", BZ, Plate::None, false, NONE, None, RED, [Op::Glyph("📌", F)]),
    sym!("bz_memo", "Notes / memo", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("📝", F)]),
    sym!("bz_news", "News / report", BZ, Plate::None, false, NONE, None, BLK, [Op::Glyph("📰", F)]),
    sym!("bz_signal", "Signal / connection", BZ, Plate::None, false, NONE, None, BLK, [
        Op::Fill(&[(0.08, 0.72), (0.24, 0.72), (0.24, 0.92), (0.08, 0.92)]),
        Op::Fill(&[(0.32, 0.54), (0.48, 0.54), (0.48, 0.92), (0.32, 0.92)]),
        Op::Fill(&[(0.56, 0.34), (0.72, 0.34), (0.72, 0.92), (0.56, 0.92)]),
        Op::Fill(&[(0.8, 0.12), (0.96, 0.12), (0.96, 0.92), (0.8, 0.92)]),
    ]),
];

pub fn find(id: &str) -> Option<&'static SymbolDef> {
    SYMBOLS.iter().find(|s| s.id == id)
}

/// Fonts holding the symbol glyphs, in the order they are tried.
pub const SYMBOL_FONTS: &[&str] = &["Segoe UI Symbol", "Segoe UI Emoji", "Segoe UI Historic", "Arial Unicode MS", "Segoe UI"];

fn circle_pts(cx: f32, cy: f32, r: f32, n: usize) -> Vec<P> {
    (0..n).map(|i| {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        P::new(cx + r * a.cos(), cy + r * a.sin())
    }).collect()
}

/// Plate outline in a square of side `s` at (x, y), and the inner (ink) box.
fn plate_geometry(plate: Plate, x: f32, y: f32, s: f32, slash: bool) -> (Vec<P>, [f32; 4]) {
    let u = |px: f32, py: f32| P::new(x + px * s, y + py * s);
    let inner = |a: f32, b: f32, c: f32, d: f32| [x + a * s, y + b * s, x + c * s, y + d * s];
    match plate {
        Plate::None => (vec![], inner(0.0, 0.0, 1.0, 1.0)),
        Plate::Circle => {
            let k = if slash { 0.24 } else { 0.21 };
            (circle_pts(x + s / 2.0, y + s / 2.0, s / 2.0, 96), inner(k, k, 1.0 - k, 1.0 - k))
        }
        Plate::Square => (vec![u(0.0, 0.0), u(1.0, 0.0), u(1.0, 1.0), u(0.0, 1.0)], inner(0.14, 0.14, 0.86, 0.86)),
        Plate::Rounded => {
            let r = 0.14;
            let mut v = Vec::new();
            for (cx, cy, start) in [(1.0 - r, r, -90.0f32), (1.0 - r, 1.0 - r, 0.0), (r, 1.0 - r, 90.0), (r, r, 180.0)] {
                for i in 0..=8 {
                    let a = (start + i as f32 * 90.0 / 8.0).to_radians();
                    v.push(u(cx + r * a.cos(), cy + r * a.sin()));
                }
            }
            (v, inner(0.15, 0.15, 0.85, 0.85))
        }
        Plate::Triangle => (vec![u(0.5, 0.05), u(0.98, 0.91), u(0.02, 0.91)], inner(0.31, 0.4, 0.69, 0.8)),
        Plate::TriangleDown => (vec![u(0.02, 0.09), u(0.98, 0.09), u(0.5, 0.95)], inner(0.33, 0.2, 0.67, 0.54)),
        Plate::Octagon => {
            let r = 0.5 / (22.5f32.to_radians()).cos();
            let v = (0..8).map(|i| {
                let a = (22.5 + i as f32 * 45.0).to_radians();
                u(0.5 + r * a.cos() * 0.98, 0.5 + r * a.sin() * 0.98)
            }).collect();
            (v, inner(0.12, 0.12, 0.88, 0.88))
        }
        Plate::Diamond => (vec![u(0.5, 0.0), u(1.0, 0.5), u(0.5, 1.0), u(0.0, 0.5)], inner(0.27, 0.27, 0.73, 0.73)),
    }
}

/// Draws a symbol into the pixmap, filling the box (x, y, w, h) (kept square
/// for plates). `fill`, `border` and `ink` are the colours to use.
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, id: &str, x: f32, y: f32, w: f32, h: f32, fill: [u8; 4], border: Option<[u8; 4]>, ink: [u8; 4], op: f32) {
    let Some(def) = find(id) else { return };
    let s = w.min(h).max(1.0);
    let (sx, sy) = (x + (w - s) / 2.0, y + (h - s) / 2.0);
    let id_t = Transform::identity();
    let (outline, ib) = plate_geometry(def.plate, sx, sy, s, def.slash);
    let bw = s * if matches!(def.plate, Plate::Triangle | Plate::TriangleDown) { 0.075 } else { 0.08 };
    if !outline.is_empty() {
        if let Some(path) = poly_path(&outline, true) {
            if fill[3] > 0 {
                pm.fill_path(&path, &color_paint(fill, op), FillRule::Winding, id_t, None);
            }
        }
        if let Some(bc) = border {
            // Border kept inside the plate.
            let c = P::new(sx + s / 2.0, sy + s / 2.0);
            let f = (s - bw * 1.05) / s;
            let inset: Vec<P> = outline.iter().map(|p| P::new(c.x + (p.x - c.x) * f, c.y + (p.y - c.y) * f)).collect();
            if let Some(path) = poly_path(&inset, true) {
                let st = Stroke { width: bw, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&path, &color_paint(bc, op), &st, id_t, None);
            }
        }
    }
    // Ink in the square centred in the inner box.
    let (ix0, iy0, ix1, iy1) = (ib[0], ib[1], ib[2], ib[3]);
    let side = (ix1 - ix0).min(iy1 - iy0);
    let (ox, oy) = ((ix0 + ix1 - side) / 2.0, (iy0 + iy1 - side) / 2.0);
    let map = |px: f32, py: f32| P::new(ox + px * side, oy + py * side);
    let paint = color_paint(ink, op);
    let stroke = |wu: f32| Stroke { width: (wu * side).max(0.8), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    for o in def.ops {
        match o {
            Op::Fill(pts) => {
                let v: Vec<P> = pts.iter().map(|(a, b)| map(*a, *b)).collect();
                if let Some(p) = poly_path(&v, true) {
                    pm.fill_path(&p, &paint, FillRule::Winding, id_t, None);
                }
            }
            Op::Line(pts, wu) | Op::Closed(pts, wu) => {
                let v: Vec<P> = pts.iter().map(|(a, b)| map(*a, *b)).collect();
                if let Some(p) = poly_path(&v, matches!(o, Op::Closed(..))) {
                    pm.stroke_path(&p, &paint, &stroke(*wu), id_t, None);
                }
            }
            Op::Dot(cx, cy, r) => {
                let c = map(*cx, *cy);
                if let Some(p) = PathBuilder::from_circle(c.x, c.y, (r * side).max(0.5)) {
                    pm.fill_path(&p, &paint, FillRule::Winding, id_t, None);
                }
            }
            Op::Ring(cx, cy, r, wu) => {
                let c = map(*cx, *cy);
                if let Some(p) = PathBuilder::from_circle(c.x, c.y, (r * side).max(0.5)) {
                    pm.stroke_path(&p, &paint, &stroke(*wu), id_t, None);
                }
            }
            Op::Arc(cx, cy, r, a0, a1, wu) => {
                let n = 32;
                let v: Vec<P> = (0..=n).map(|i| {
                    let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                    map(cx + r * a.cos(), cy + r * a.sin())
                }).collect();
                if let Some(p) = poly_path(&v, false) {
                    pm.stroke_path(&p, &paint, &stroke(*wu), id_t, None);
                }
            }
            Op::Text(t, b) => {
                let bx = (ox + b[0] * side, oy + b[1] * side, ox + b[2] * side, oy + b[3] * side);
                draw_text_fit(pm, &["Arial", "Segoe UI"], true, t, bx, ink, op);
            }
            Op::Glyph(t, b) => {
                let bx = (ox + b[0] * side, oy + b[1] * side, ox + b[2] * side, oy + b[3] * side);
                if !draw_text_fit(pm, SYMBOL_FONTS, false, t, bx, ink, op) {
                    draw_text_fit(pm, &["Arial", "Segoe UI"], true, "?", bx, ink, op);
                }
            }
        }
    }
    if def.slash {
        let c = P::new(sx + s / 2.0, sy + s / 2.0);
        let r = s / 2.0 - bw;
        let d = r * std::f32::consts::FRAC_1_SQRT_2;
        if let (Some(bc), Some(p)) = (border, poly_path(&[P::new(c.x - d, c.y - d), P::new(c.x + d, c.y + d)], false)) {
            let st = Stroke { width: bw, line_cap: LineCap::Butt, ..Default::default() };
            pm.stroke_path(&p, &color_paint(bc, op), &st, id_t, None);
        }
    }
}

/// True when every glyph the symbol needs is in an installed font.
pub fn glyphs_available(def: &SymbolDef) -> bool {
    def.ops.iter().all(|o| match o {
        Op::Glyph(t, _) => SYMBOL_FONTS.iter().any(|f| {
            crate::fonts::font(f, false, false).map(|font| {
                use ab_glyph::Font;
                t.chars().filter(|c| *c != '\u{FE0F}').all(|c| font.glyph_id(c).0 != 0)
            }).unwrap_or(false)
        }),
        _ => true,
    })
}
