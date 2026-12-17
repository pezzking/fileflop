//! Fileflop's icons, drawn with lines on a 24×24 grid (so they need no picture files or icon font).

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Home,
    Picture,
    Clock,
    Star,
    StarFull,
    Link,
    Trash,
    Search,
    Grid,
    List,
    /// Three panes side by side: the files as columns.
    Columns,
    Plus,
    Minus,
    Palette,
    Gear,
    Sun,
    Moon,
    Right,
    Down,
    Left,
    Up,
    Download,
    Upload,
    Pencil,
    Close,
    Folder,
    FolderPlus,
    Info,
    Zip,
    Copy,
    Move,
    Restore,
    Open,
    Check,
    File,
    Eye,
    People,
    Server,
    Lock,
    /// The lock opened: what is stored here isn't encrypted.
    Unlocked,
    Exit,
    Menu,
    /// Three sliders: the control panel.
    Sliders,
    /// An envelope: e-mail.
    Mail,
    /// Cards stacked: a collection.
    Stack,
    /// One person.
    Person,
    /// A key: keys for other programs.
    Key,
    Calendar,
    /// A pushpin: a pad kept at the top of the list.
    Pin,
    /// A globe: the languages.
    Globe,
}

pub fn draw(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), egui::vec2(s, s));
    let pt = |x: f32, y: f32| Pos2::new(r.min.x + x / 24.0 * s, r.min.y + y / 24.0 * s);
    let st = Stroke::new((s / 24.0 * 1.7).max(1.1), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    };
    let circle = |x: f32, y: f32, rad: f32| {
        p.circle_stroke(pt(x, y), rad / 24.0 * s, st);
    };
    let dot = |x: f32, y: f32, rad: f32| {
        p.circle_filled(pt(x, y), rad / 24.0 * s, color);
    };
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32, rad: f32| {
        p.rect_stroke(Rect::from_min_max(pt(x0, y0), pt(x1, y1)), rad / 24.0 * s, st, egui::StrokeKind::Middle);
    };
    let arc = |cx: f32, cy: f32, rad: f32, from: f32, to: f32| {
        let n = 16;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32).to_radians();
                pt(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, st));
    };
    let star = |fill: bool| {
        let pts: Vec<Pos2> = (0..10)
            .map(|i| {
                let a = (-90.0 + i as f32 * 36.0f32).to_radians();
                let rad = if i % 2 == 0 { 9.2 } else { 4.1 };
                pt(12.0 + rad * a.cos(), 12.6 + rad * a.sin())
            })
            .collect();
        if fill {
            let c = pt(12.0, 12.6);
            for i in 0..10 {
                p.add(Shape::convex_polygon(vec![c, pts[i], pts[(i + 1) % 10]], color, Stroke::new(0.5, color)));
            }
        }
        p.add(Shape::closed_line(pts, st));
    };

    match icon {
        Icon::Home => {
            line(&[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)]);
            line(&[(5.8, 10.0), (5.8, 19.5), (18.2, 19.5), (18.2, 10.0)]);
            line(&[(10.0, 19.5), (10.0, 14.0), (14.0, 14.0), (14.0, 19.5)]);
        }
        Icon::Picture => {
            boxed(3.5, 5.0, 20.5, 19.0, 2.5);
            dot(8.5, 9.8, 1.5);
            line(&[(4.5, 17.5), (9.5, 12.8), (13.0, 16.0), (16.0, 13.4), (19.8, 17.2)]);
        }
        Icon::Calendar => {
            boxed(4.0, 5.5, 20.0, 20.0, 2.4);
            line(&[(4.0, 10.0), (20.0, 10.0)]);
            line(&[(8.5, 3.5), (8.5, 7.0)]);
            line(&[(15.5, 3.5), (15.5, 7.0)]);
        }
        Icon::Clock => {
            circle(12.0, 12.0, 8.3);
            line(&[(12.0, 7.4), (12.0, 12.2), (15.4, 14.2)]);
        }
        Icon::Star => star(false),
        Icon::StarFull => star(true),
        Icon::Link => {
            arc(8.2, 15.8, 4.2, 45.0, 315.0);
            arc(15.8, 8.2, 4.2, 225.0, 495.0);
            line(&[(9.4, 14.6), (14.6, 9.4)]);
        }
        Icon::Trash => {
            line(&[(4.5, 7.0), (19.5, 7.0)]);
            line(&[(9.2, 7.0), (9.8, 4.4), (14.2, 4.4), (14.8, 7.0)]);
            line(&[(6.4, 7.2), (7.4, 19.6), (16.6, 19.6), (17.6, 7.2)]);
            line(&[(10.2, 10.4), (10.5, 16.4)]);
            line(&[(13.8, 10.4), (13.5, 16.4)]);
        }
        Icon::Search => {
            circle(10.8, 10.8, 6.0);
            line(&[(15.3, 15.3), (20.0, 20.0)]);
        }
        Icon::Grid => {
            boxed(4.2, 4.2, 10.4, 10.4, 1.6);
            boxed(13.6, 4.2, 19.8, 10.4, 1.6);
            boxed(4.2, 13.6, 10.4, 19.8, 1.6);
            boxed(13.6, 13.6, 19.8, 19.8, 1.6);
        }
        Icon::Columns => {
            boxed(3.5, 5.0, 20.5, 19.0, 2.0);
            line(&[(9.2, 5.0), (9.2, 19.0)]);
            line(&[(14.8, 5.0), (14.8, 19.0)]);
        }
        Icon::List => {
            for y in [6.5, 12.0, 17.5] {
                dot(5.0, y, 1.2);
                line(&[(9.0, y), (20.0, y)]);
            }
        }
        Icon::Menu => {
            for y in [6.5, 12.0, 17.5] {
                line(&[(4.5, y), (19.5, y)]);
            }
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Minus => line(&[(5.0, 12.0), (19.0, 12.0)]),
        // A painter's palette: a round board with a bite for the thumb, and four spots of paint.
        Icon::Palette => {
            arc(12.0, 12.0, 8.5, 70.0, 380.0);
            arc(18.5, 18.5, 3.9, -67.4, -202.6);
            dot(7.9, 11.0, 1.35);
            dot(10.4, 7.2, 1.35);
            dot(14.9, 7.4, 1.35);
            dot(8.6, 15.4, 1.35);
        }
        Icon::Gear => {
            circle(12.0, 12.0, 3.2);
            circle(12.0, 12.0, 6.8);
            for i in 0..8 {
                let a = (i as f32 * 45.0f32).to_radians();
                line(&[(12.0 + 6.8 * a.cos(), 12.0 + 6.8 * a.sin()), (12.0 + 9.4 * a.cos(), 12.0 + 9.4 * a.sin())]);
            }
        }
        Icon::Sun => {
            circle(12.0, 12.0, 4.0);
            for i in 0..8 {
                let a = (i as f32 * 45.0f32).to_radians();
                line(&[(12.0 + 6.6 * a.cos(), 12.0 + 6.6 * a.sin()), (12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin())]);
            }
        }
        Icon::Moon => {
            arc(12.0, 12.0, 8.0, 50.0, 310.0);
            arc(16.6, 12.0, 6.9, 118.0, 242.0);
        }
        Icon::Right => line(&[(9.5, 6.0), (15.5, 12.0), (9.5, 18.0)]),
        Icon::Left => line(&[(14.5, 6.0), (8.5, 12.0), (14.5, 18.0)]),
        Icon::Down => line(&[(6.0, 9.5), (12.0, 15.5), (18.0, 9.5)]),
        Icon::Up => {
            line(&[(12.0, 19.0), (12.0, 5.5)]);
            line(&[(6.5, 11.0), (12.0, 5.5), (17.5, 11.0)]);
        }
        Icon::Download => {
            line(&[(12.0, 4.5), (12.0, 15.0)]);
            line(&[(7.5, 10.8), (12.0, 15.2), (16.5, 10.8)]);
            line(&[(4.8, 16.0), (4.8, 19.4), (19.2, 19.4), (19.2, 16.0)]);
        }
        Icon::Upload => {
            line(&[(12.0, 15.4), (12.0, 4.8)]);
            line(&[(7.5, 9.2), (12.0, 4.8), (16.5, 9.2)]);
            line(&[(4.8, 16.0), (4.8, 19.4), (19.2, 19.4), (19.2, 16.0)]);
        }
        Icon::Pencil => {
            closed(&[(15.4, 4.6), (19.4, 8.6), (9.0, 19.0), (4.6, 19.4), (5.0, 15.0)]);
            line(&[(13.2, 6.8), (17.2, 10.8)]);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Folder => {
            closed(&[(3.5, 6.5), (9.6, 6.5), (11.6, 8.8), (20.5, 8.8), (20.5, 18.8), (3.5, 18.8)]);
        }
        Icon::FolderPlus => {
            closed(&[(3.5, 6.5), (9.6, 6.5), (11.6, 8.8), (20.5, 8.8), (20.5, 18.8), (3.5, 18.8)]);
            line(&[(12.0, 11.4), (12.0, 16.4)]);
            line(&[(9.5, 13.9), (14.5, 13.9)]);
        }
        Icon::Info => {
            circle(12.0, 12.0, 8.3);
            line(&[(12.0, 11.2), (12.0, 16.4)]);
            dot(12.0, 8.0, 1.1);
        }
        Icon::Zip => {
            boxed(5.0, 3.8, 19.0, 20.2, 2.4);
            for (i, y) in [6.2, 8.6, 11.0, 13.4].iter().enumerate() {
                let x = if i % 2 == 0 { 11.0 } else { 13.0 };
                line(&[(x - 1.0, *y), (x + 1.0, *y)]);
            }
            boxed(10.4, 15.2, 13.6, 18.0, 0.8);
        }
        Icon::Copy => {
            boxed(8.4, 8.4, 19.6, 19.6, 2.2);
            line(&[(15.6, 5.6), (15.6, 4.4), (4.4, 4.4), (4.4, 15.6), (5.6, 15.6)]);
        }
        Icon::Move => {
            closed(&[(3.5, 6.5), (9.6, 6.5), (11.6, 8.8), (20.5, 8.8), (20.5, 18.8), (3.5, 18.8)]);
            line(&[(8.6, 13.8), (15.4, 13.8)]);
            line(&[(13.0, 11.4), (15.4, 13.8), (13.0, 16.2)]);
        }
        Icon::Restore => {
            arc(12.4, 12.4, 7.4, -60.0, 200.0);
            line(&[(3.4, 9.4), (5.5, 14.9), (10.6, 12.4)]);
        }
        Icon::Open => {
            line(&[(13.5, 4.5), (19.5, 4.5), (19.5, 10.5)]);
            line(&[(19.5, 4.5), (11.0, 13.0)]);
            line(&[(10.0, 6.0), (4.5, 6.0), (4.5, 19.5), (18.0, 19.5), (18.0, 14.0)]);
        }
        Icon::Check => line(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]),
        Icon::File => {
            closed(&[(6.0, 3.8), (14.0, 3.8), (18.5, 8.3), (18.5, 20.2), (6.0, 20.2)]);
            line(&[(13.6, 4.2), (13.6, 8.8), (18.2, 8.8)]);
        }
        Icon::Eye => {
            arc(12.0, 17.0, 10.0, 215.0, 325.0);
            arc(12.0, 7.0, 10.0, 35.0, 145.0);
            circle(12.0, 12.0, 2.8);
        }
        Icon::People => {
            circle(9.0, 8.6, 3.3);
            arc(9.0, 20.0, 6.4, 198.0, 342.0);
            arc(16.2, 8.8, 2.7, 270.0, 450.0);
            arc(16.4, 20.0, 5.4, 280.0, 344.0);
        }
        Icon::Person => {
            circle(12.0, 8.6, 3.4);
            arc(12.0, 20.4, 6.8, 200.0, 340.0);
        }
        Icon::Key => {
            circle(8.2, 15.8, 3.6);
            line(&[(10.8, 13.2), (19.4, 4.6)]);
            line(&[(16.2, 7.8), (18.8, 10.4)]);
            line(&[(13.4, 10.6), (15.4, 12.6)]);
        }
        Icon::Server => {
            boxed(4.0, 4.6, 20.0, 10.8, 2.0);
            boxed(4.0, 13.2, 20.0, 19.4, 2.0);
            dot(7.4, 7.7, 1.0);
            dot(7.4, 16.3, 1.0);
            line(&[(11.0, 7.7), (16.6, 7.7)]);
            line(&[(11.0, 16.3), (16.6, 16.3)]);
        }
        Icon::Lock => {
            boxed(5.6, 10.6, 18.4, 19.8, 2.2);
            arc(12.0, 10.6, 4.2, 180.0, 360.0);
            dot(12.0, 15.2, 1.2);
        }
        Icon::Unlocked => {
            boxed(5.6, 10.6, 18.4, 19.8, 2.2);
            // (The shackle lifted, its left leg out of the lock.)
            arc(12.0, 5.6, 4.2, 180.0, 360.0);
            line(&[(16.2, 5.6), (16.2, 10.6)]);
            line(&[(7.8, 5.6), (7.8, 6.6)]);
            dot(12.0, 15.2, 1.2);
        }
        Icon::Exit => {
            line(&[(10.0, 4.6), (5.2, 4.6), (5.2, 19.4), (10.0, 19.4)]);
            line(&[(10.4, 12.0), (19.6, 12.0)]);
            line(&[(16.0, 8.2), (19.8, 12.0), (16.0, 15.8)]);
        }
        Icon::Sliders => {
            for (y, x) in [(6.5, 9.0), (12.0, 15.0), (17.5, 7.5)] {
                line(&[(4.5, y), (x - 2.3, y)]);
                line(&[(x + 2.3, y), (19.5, y)]);
                circle(x, y, 2.3);
            }
        }
        Icon::Mail => {
            boxed(3.6, 6.0, 20.4, 18.0, 2.0);
            line(&[(4.4, 7.2), (12.0, 13.0), (19.6, 7.2)]);
        }
        Icon::Pin => {
            closed(&[(8.6, 4.0), (15.4, 4.0), (14.2, 5.4), (14.2, 10.2), (17.6, 14.2), (6.4, 14.2), (9.8, 10.2), (9.8, 5.4)]);
            line(&[(12.0, 14.2), (12.0, 20.6)]);
        }
        Icon::Globe => {
            circle(12.0, 12.0, 8.6);
            line(&[(3.6, 12.0), (20.4, 12.0)]);
            // (The meridian: two arcs that meet at the poles.)
            let w = 4.2;
            let pts = |side: f32| (0..=16).map(|i| {
                let a = (-90.0 + 180.0 * i as f32 / 16.0f32).to_radians();
                (12.0 + side * w * a.cos(), 12.0 + 8.6 * a.sin())
            }).collect::<Vec<_>>();
            line(&pts(1.0));
            line(&pts(-1.0));
        }
        Icon::Stack => {
            boxed(4.0, 9.5, 20.0, 19.8, 2.2);
            line(&[(6.2, 6.6), (17.8, 6.6)]);
            line(&[(8.4, 3.8), (15.6, 3.8)]);
        }
    }
}
