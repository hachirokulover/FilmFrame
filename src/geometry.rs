use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    fn length(self) -> f32 {
        self.x.hypot(self.y)
    }
    fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }
    fn pixels(self, size: [u32; 2]) -> Self {
        Self::new(self.x * size[0] as f32, self.y * size[1] as f32)
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}
impl Sub for Point {
    type Output = Point;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}
impl Mul<f32> for Point {
    type Output = Point;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Rotation {
    #[default]
    #[value(name = "0")]
    None,
    #[value(name = "90")]
    Right,
    #[value(name = "180")]
    Half,
    #[value(name = "270")]
    Left,
}

impl Rotation {
    pub fn degrees(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Right => 90,
            Self::Half => 180,
            Self::Left => 270,
        }
    }

    pub fn then(self, next: Self) -> Self {
        match (self.degrees() + next.degrees()) % 360 {
            90 => Self::Right,
            180 => Self::Half,
            270 => Self::Left,
            _ => Self::None,
        }
    }

    pub fn size<T>(self, [width, height]: [T; 2]) -> [T; 2] {
        match self {
            Self::Right | Self::Left => [height, width],
            _ => [width, height],
        }
    }

    /// Map a point in the rotated view back to the unrotated image.
    pub fn source_point(self, p: Point) -> Point {
        match self {
            Self::None => p,
            Self::Right => Point::new(p.y, 1. - p.x),
            Self::Half => Point::new(1. - p.x, 1. - p.y),
            Self::Left => Point::new(1. - p.y, p.x),
        }
    }

    pub fn view_point(self, p: Point) -> Point {
        let inverse = match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
            other => other,
        };
        inverse.source_point(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quad(pub [Point; 4]);

impl Quad {
    pub const FULL: Self = Self([
        Point::new(0., 0.),
        Point::new(1., 0.),
        Point::new(1., 1.),
        Point::new(0., 1.),
    ]);

    pub fn dimensions(self, size: [u32; 2]) -> [f32; 2] {
        let [a, b, c, d] = self.0.map(|p| p.pixels(size));
        [
            ((b - a).length() + (c - d).length()) * 0.5,
            ((d - a).length() + (c - b).length()) * 0.5,
        ]
    }

    pub fn angle(self, size: [u32; 2]) -> f32 {
        let [a, b, c, d] = self.0.map(|p| p.pixels(size));
        let top = b - a;
        let bottom = c - d;
        (top.y.atan2(top.x) + bottom.y.atan2(bottom.x)).to_degrees() * 0.5
    }

    pub fn valid(self) -> bool {
        let [a, b, c, d] = self.0;
        let edges = [b - a, c - b, d - c, a - d];
        self.0
            .iter()
            .all(|p| (0. ..=1.).contains(&p.x) && (0. ..=1.).contains(&p.y))
            && edges
                .iter()
                .zip(edges.iter().cycle().skip(1))
                .all(|(&first, &second)| first.cross(second) > 0.001)
    }

    pub fn project(self) -> Projection {
        let [a, b, c, d] = self.0;
        let u = b - c;
        let v = d - c;
        let residual = a - b + c - d;
        let determinant = u.cross(v);
        let (g, h) = (
            residual.cross(v) / determinant,
            u.cross(residual) / determinant,
        );
        let horizontal = b * (1. + g) - a;
        let vertical = d * (1. + h) - a;
        Projection {
            x: [horizontal.x, vertical.x, a.x, 0.],
            y: [horizontal.y, vertical.y, a.y, 0.],
            z: [g, h, 1., 0.],
        }
    }
}

#[derive(Clone, Copy)]
pub struct Projection {
    pub x: [f32; 4],
    pub y: [f32; 4],
    pub z: [f32; 4],
}

impl Projection {
    pub fn map(self, u: f32, v: f32) -> Point {
        let eval = |r: [f32; 4]| r[0] * u + r[1] * v + r[2];
        let inv = eval(self.z).recip();
        Point::new(eval(self.x) * inv, eval(self.y) * inv)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Aspect {
    #[default]
    Auto,
    Square,
    #[value(name = "645")]
    Medium645,
    #[value(name = "6x7")]
    Medium67,
    #[value(name = "6x8")]
    Medium68,
    #[value(name = "135")]
    Small135,
    #[value(name = "6x9")]
    Medium69,
    #[value(name = "4x5")]
    Large45,
    #[value(name = "6x12")]
    Medium612,
}

impl Aspect {
    pub const ALL: [Self; 9] = [
        Self::Auto,
        Self::Small135,
        Self::Medium645,
        Self::Square,
        Self::Medium67,
        Self::Medium68,
        Self::Medium69,
        Self::Large45,
        Self::Medium612,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动 · 保留实测比例",
            Self::Square => "6×6 · 1:1",
            Self::Medium645 => "645 · 56:42",
            Self::Medium67 => "6×7 · 69:56",
            Self::Medium68 => "6×8 · 76:56",
            Self::Small135 => "135 · 3:2",
            Self::Medium69 => "6×9 · 84:56",
            Self::Large45 => "4×5 · 5:4",
            Self::Medium612 => "6×12 · 2:1",
        }
    }

    fn ratio(self) -> Option<f32> {
        Some(match self {
            Self::Auto => return None,
            Self::Square => 1.,
            Self::Medium645 => 56. / 42.,
            Self::Medium67 => 69. / 56.,
            Self::Medium68 => 76. / 56.,
            Self::Small135 | Self::Medium69 => 1.5,
            Self::Large45 => 1.25,
            Self::Medium612 => 2.,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FrameFormat {
    pub label: &'static str,
    pub long_to_short: f32,
    pub estimated: bool,
}

pub fn identify(quad: Quad, size: [u32; 2], detected: bool) -> FrameFormat {
    let [w, h] = quad.dimensions(size);
    let ratio = w.max(h) / w.min(h).max(1.);
    let candidates = [
        (1., "6×6 / 1:1"),
        (69. / 56., "6×7 / 4×5"),
        (56. / 42., "645 / 6×8"),
        (1.5, "135 / 6×9"),
        (2., "6×12 / 2:1"),
        (2.4, "宽幅 / 约 2.4:1"),
    ];
    let (nominal, suggested) = candidates
        .into_iter()
        .min_by(|a, b| {
            (ratio / a.0)
                .ln()
                .abs()
                .total_cmp(&(ratio / b.0).ln().abs())
        })
        .expect("aspect candidates");
    let known = (ratio / nominal).ln().abs() <= 0.055;
    FrameFormat {
        label: if known { suggested } else { "自定义比例" },
        long_to_short: ratio,
        estimated: !detected,
    }
}

#[derive(Clone, Copy)]
pub struct Crop {
    pub projection: Projection,
    pub region: [f32; 4],
    pub width: u32,
    pub height: u32,
}

impl Crop {
    pub fn new(
        quad: Quad,
        size: [u32; 2],
        margin: f32,
        aspect: Aspect,
        max_side: Option<u32>,
    ) -> Self {
        let [width, height] = quad.dimensions(size);
        let safe_margin = margin.clamp(0., 0.18);
        let mut range = [1. - 2. * safe_margin; 2];
        let mut w = width * range[0];
        let mut h = height * range[1];
        if let Some(ratio) = aspect.ratio() {
            let target = if width >= height {
                ratio
            } else {
                ratio.recip()
            };
            if w / h > target {
                w = h * target;
                range[0] = w / width;
            } else {
                h = w / target;
                range[1] = h / height;
            }
        }
        let scale = max_side.map_or(1., |limit| (limit as f32 / w.max(h)).min(1.));
        Self {
            projection: quad.project(),
            region: [
                (1. - range[0]) * 0.5,
                (1. - range[1]) * 0.5,
                range[0],
                range[1],
            ],
            width: (w * scale).round().max(1.) as u32,
            height: (h * scale).round().max(1.) as u32,
        }
    }

    pub fn rotated(self, rotation: Rotation) -> Self {
        if rotation == Rotation::None {
            return self;
        }
        let [left, top, width, height] = self.region;
        let crop_point = |p| {
            let p = rotation.source_point(p);
            Point::new(left + p.x * width, top + p.y * height)
        };
        let origin = crop_point(Point::new(0., 0.));
        let horizontal = crop_point(Point::new(1., 0.)) - origin;
        let vertical = crop_point(Point::new(0., 1.)) - origin;
        // Fold the crop and rotation into the homography so the GPU samples the input once.
        let transform = |[x, y, offset, _]: [f32; 4]| {
            [
                x * horizontal.x + y * horizontal.y,
                x * vertical.x + y * vertical.y,
                x * origin.x + y * origin.y + offset,
                0.,
            ]
        };
        let [width, height] = rotation.size([self.width, self.height]);
        Self {
            projection: Projection {
                x: transform(self.projection.x),
                y: transform(self.projection.y),
                z: transform(self.projection.z),
            },
            region: [0., 0., 1., 1.],
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Detection {
    pub quad: Quad,
    pub confidence: f32,
    pub found: bool,
}

#[derive(Clone, Copy)]
struct Edge {
    along: f32,
    depth: f32,
    strength: f32,
    sign: f32,
}

#[derive(Clone, Copy, Default)]
struct Line {
    slope: f32,
    center_depth: f32,
    confidence: f32,
}

fn sample(
    rgb: &[[f32; 3]],
    width: usize,
    height: usize,
    side: usize,
    along: usize,
    depth: usize,
) -> [f32; 3] {
    let (x, y) = match side {
        0 => (along, depth),
        1 => (width - 1 - depth, along),
        2 => (along, height - 1 - depth),
        _ => (depth, along),
    };
    rgb[y * width + x]
}

fn side_lengths(width: usize, height: usize, side: usize) -> (usize, usize) {
    if side % 2 == 0 {
        (width, height)
    } else {
        (height, width)
    }
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.25 * r + 0.60 * g + 0.15 * b
}

fn line_candidates(
    rgb: &[[f32; 3]],
    width: usize,
    height: usize,
    side: usize,
    anchor: Option<Line>,
) -> (Vec<Vec<Edge>>, usize, usize) {
    let (along_len, depth_len) = side_lengths(width, height, side);
    let radius = if depth_len > 500 { 3 } else { 2 };
    let end = depth_len * 34 / 100;
    let mut rays = Vec::new();
    let ray_count = (along_len / 5).clamp(10, 56);
    for ray in 0..ray_count {
        let along = ((0.12 + 0.76 * ray as f32 / (ray_count - 1) as f32) * (along_len - 1) as f32)
            .round() as usize;
        let coordinate = along as f32 - (along_len - 1) as f32 * 0.5;
        let (start, end) = anchor.map_or((radius + 1, end), |outer| {
            let depth = outer.center_depth + outer.slope * coordinate;
            let max_gap = (depth_len as f32 * 0.10).max(8.);
            (
                (depth.ceil() as usize + radius + 1).max(radius + 1),
                ((depth + max_gap).ceil() as usize).min(end),
            )
        });
        let mut candidates = Vec::new();
        for depth in start..end {
            let mut delta = [0.; 3];
            for step in 1..=radius {
                let inside = sample(rgb, width, height, side, along, depth + step);
                let outside = sample(rgb, width, height, side, along, depth - step);
                for ch in 0..3 {
                    delta[ch] += (inside[ch] - outside[ch]) / radius as f32;
                }
            }
            let strength = ((delta[0].powi(2) + delta[1].powi(2) + delta[2].powi(2)) / 3.).sqrt();
            let light_change = luminance(delta);
            if strength > 0.028 && (anchor.is_none() || light_change < -0.021) {
                candidates.push(Edge {
                    along: coordinate,
                    depth: depth as f32,
                    strength,
                    sign: light_change.signum(),
                });
            }
        }
        candidates.sort_unstable_by(|a, b| {
            let rank = |e: &Edge| e.strength / (1. + 2. * e.depth / depth_len as f32);
            rank(b).total_cmp(&rank(a))
        });
        let mut selected: Vec<Edge> = Vec::new();
        for edge in candidates {
            if selected
                .iter()
                .all(|c| (c.depth - edge.depth).abs() > (radius * 2) as f32)
            {
                selected.push(edge);
                if selected.len() == 6 {
                    break;
                }
            }
        }
        rays.push(selected);
    }
    (rays, along_len, depth_len)
}

fn fit_side(
    rgb: &[[f32; 3]],
    width: usize,
    height: usize,
    side: usize,
    anchor: Option<Line>,
) -> Line {
    let (rays, along, deep) = line_candidates(rgb, width, height, side, anchor);
    let centered = (along - 1) as f32 * 0.5;
    let tolerance = (deep as f32 * 0.004).clamp(1.6, 4.5);
    let mut best = (0., 0., 0., 1.);
    let bins_len = (deep as f32 * 0.39 / tolerance).ceil() as usize + 2;
    let mut votes = vec![[0_f32; 2]; bins_len];
    for step in -75..=75 {
        let slope = step as f32 * 0.006;
        if anchor.is_some_and(|outer| (slope - outer.slope).abs() > 0.048) {
            continue;
        }
        votes.fill([0., 0.]);
        for edge in rays.iter().flatten() {
            let intercept = (edge.depth - slope * edge.along) / tolerance;
            if intercept < 0. || intercept >= (bins_len - 1) as f32 {
                continue;
            }
            let bin = intercept as usize;
            let direction = usize::from(edge.sign > 0.);
            let weight = (edge.strength * 4.).min(1.) + 0.25;
            let fraction = intercept.fract();
            votes[bin][direction] += weight * (1. - fraction);
            votes[bin + 1][direction] += weight * fraction;
        }
        for (bin, pair) in votes.iter().enumerate() {
            let depth = bin as f32 * tolerance;
            if depth < 2. || depth > deep as f32 * 0.32 {
                continue;
            }
            let score = |i: usize| (pair[i] + 0.30 * pair[1 - i]) / (1. + depth / deep as f32);
            for direction in 0..2 {
                let value = score(direction);
                if value > best.0 {
                    best = (value, slope, depth, if direction == 1 { 1. } else { -1. });
                }
            }
        }
    }
    let (_, mut slope, mut depth, sign) = best;
    let mut confidence = 0.;
    for pass in 0..3 {
        let cutoff = tolerance * if pass == 0 { 2.2 } else { 1.50 };
        let mut hits = 0;
        let mut first = f32::INFINITY;
        let mut last = f32::NEG_INFINITY;
        let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0., 0., 0., 0., 0.);
        let mut contrast = 0.;
        for ray in &rays {
            let distance = |e: &Edge| (e.depth - depth - slope * e.along).abs();
            if let Some(edge) = ray.iter().filter(|e| distance(e) <= cutoff).min_by(|a, b| {
                let rank = |e: &Edge| {
                    distance(e) - e.strength.min(0.5) * 1.5
                        + if e.sign != sign { cutoff * 0.62 } else { 0. }
                };
                rank(a).total_cmp(&rank(b))
            }) {
                let x = edge.along;
                let y = edge.depth;
                let weight = edge.strength.min(0.40) + 0.06;
                n += weight;
                sx += x * weight;
                sy += y * weight;
                sxx += x * x * weight;
                sxy += x * y * weight;
                first = first.min(x);
                last = last.max(x);
                hits += 1;
                contrast += edge.strength;
            }
        }
        let determinant = n * sxx - sx * sx;
        if determinant <= 1. || hits < 5 {
            break;
        }
        slope = (n * sxy - sx * sy) / determinant;
        depth = (sy - slope * sx) / n;
        let coverage = ((last - first) / (centered * 1.52)).clamp(0., 1.);
        let strength = (contrast / hits as f32 * 7.).clamp(0., 1.);
        confidence = hits as f32 / rays.len() as f32 * coverage.sqrt() * (0.62 + 0.38 * strength);
    }
    Line {
        slope,
        center_depth: depth,
        confidence,
    }
}

// A clear rebate has nearly constant transmission and is brighter than the exposed frame.
fn has_rebate(rgb: &[[f32; 3]], width: usize, height: usize, side: usize, line: Line) -> bool {
    let (along, deep) = side_lengths(width, height, side);
    let center = (along - 1) as f32 * 0.5;
    let step = (deep as f32 * 0.006).clamp(3., 6.).round() as usize;
    let mut rebate = Vec::with_capacity(32);
    let mut brighter = 0;
    for ray in 0..32 {
        let along = ((0.17 + 0.66 * ray as f32 / 31.) * (along - 1) as f32).round() as usize;
        let depth = (line.center_depth + line.slope * (along as f32 - center)).round() as usize;
        if depth < step || depth + step >= deep {
            continue;
        }
        let outside = luminance(sample(rgb, width, height, side, along, depth - step));
        let inside = luminance(sample(rgb, width, height, side, along, depth + step));
        rebate.push(outside);
        brighter += usize::from(outside - inside > 0.026);
    }
    if rebate.len() < 24 || brighter * 4 < rebate.len() * 3 {
        return false;
    }
    rebate.sort_unstable_by(f32::total_cmp);
    let lower = rebate[rebate.len() / 5];
    let upper = rebate[rebate.len() * 4 / 5];
    lower > 0.13 && upper - lower < 0.055
}

pub fn detect(rgb: &[[f32; 3]], width: usize, height: usize) -> Detection {
    let fallback = Detection {
        quad: Quad::FULL,
        confidence: 0.,
        found: false,
    };
    if width.min(height) < 45 {
        return fallback;
    }
    let outer = std::array::from_fn(|side| fit_side(rgb, width, height, side, None));
    let first = quadrilateral(outer, width, height);
    if !first.found {
        return first;
    }
    let mut aperture = outer;
    let mut rebate_sides = 0;
    let mut replaced = false;
    // A holder can add a second, stronger border. Refine only when the clear strip
    // corroborates the picture edge on at least three sides of the same frame.
    for (side, edge) in aperture.iter_mut().enumerate() {
        if has_rebate(rgb, width, height, side, *edge) {
            rebate_sides += 1;
            continue;
        }
        let inner = fit_side(rgb, width, height, side, Some(*edge));
        if inner.confidence >= 0.50 && has_rebate(rgb, width, height, side, inner) {
            *edge = inner;
            rebate_sides += 1;
            replaced = true;
        }
    }
    if replaced && rebate_sides >= 3 {
        let refined = quadrilateral(aperture, width, height);
        if refined.found {
            return refined;
        }
    }
    first
}

fn quadrilateral([top, right, bottom, left]: [Line; 4], width: usize, height: usize) -> Detection {
    let confidence = [top, right, bottom, left]
        .into_iter()
        .map(|line| line.confidence)
        .fold(1_f32, f32::min);
    let fallback = Detection {
        quad: Quad::FULL,
        confidence,
        found: false,
    };
    if confidence < 0.46
        || (top.slope + bottom.slope).abs() > 0.17
        || (right.slope + left.slope).abs() > 0.17
        || (top.slope + left.slope).abs() > 0.24
    {
        return fallback;
    }
    let w = (width - 1) as f32;
    let h = (height - 1) as f32;
    // Horizontal lines are y = a*x+b; vertical lines are x = c*y+d.
    let t = (top.slope, top.center_depth - top.slope * w * 0.5);
    let b = (
        -bottom.slope,
        h - bottom.center_depth + bottom.slope * w * 0.5,
    );
    let l = (left.slope, left.center_depth - left.slope * h * 0.5);
    let r = (-right.slope, w - right.center_depth + right.slope * h * 0.5);
    let intersection = |(a, b): (f32, f32), (c, d): (f32, f32)| {
        let x = (c * b + d) / (1. - a * c);
        let y = a * x + b;
        Point::new((x + 0.5) / width as f32, (y + 0.5) / height as f32)
    };
    let quad = Quad([
        intersection(t, l),
        intersection(t, r),
        intersection(b, r),
        intersection(b, l),
    ]);
    let [qw, qh] = quad.dimensions([width as u32, height as u32]);
    if !quad.valid() || qw < w * 0.48 || qh < h * 0.48 {
        return fallback;
    }
    Detection {
        quad,
        confidence,
        found: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_crop_keeps_the_perspective_and_inset() {
        let quad = Quad([
            Point::new(0.12, 0.10),
            Point::new(0.91, 0.14),
            Point::new(0.83, 0.93),
            Point::new(0.07, 0.81),
        ]);
        let crop = Crop::new(quad, [1600, 1000], 0.08, Aspect::Auto, None);
        let [left, top, width, height] = crop.region;
        for (rotation, source, dims) in [
            (Rotation::None, (0.2, 0.7), [crop.width, crop.height]),
            (Rotation::Right, (0.7, 0.8), [crop.height, crop.width]),
            (Rotation::Half, (0.8, 0.3), [crop.width, crop.height]),
            (Rotation::Left, (0.3, 0.2), [crop.height, crop.width]),
        ] {
            let rotated = crop.rotated(rotation);
            assert_eq!([rotated.width, rotated.height], dims);
            let [west, north, span_x, span_y] = rotated.region;
            let actual = rotated
                .projection
                .map(west + 0.2 * span_x, north + 0.7 * span_y);
            let expected = crop
                .projection
                .map(left + source.0 * width, top + source.1 * height);
            assert!((actual - expected).length() < 0.00001, "{rotation:?}");
            let displayed = rotation.view_point(Point::new(source.0, source.1));
            assert!((displayed - Point::new(0.2, 0.7)).length() < 0.00001);
        }
    }

    #[test]
    fn aperture_wins_over_darker_holder_outside_clear_rebate() {
        let (width, height) = (500, 410);
        let mut scan = vec![[0.015; 3]; width * height];
        for y in 42..368 {
            for x in 48..452 {
                let inside = (62..438).contains(&x) && (56..354).contains(&y);
                scan[y * width + x] = if inside {
                    let light = 0.54 - (x as f32 / width as f32) * 0.30;
                    [light, light * 0.47, light * 0.25]
                } else {
                    [0.71, 0.34, 0.18]
                };
            }
        }
        let result = detect(&scan, width, height);
        assert!(result.found);
        for (corner, (x, y)) in
            result
                .quad
                .0
                .iter()
                .zip([(62., 56.), (438., 56.), (438., 354.), (62., 354.)])
        {
            assert!((corner.x * width as f32 - x).abs() < 1.5, "{corner:?}");
            assert!((corner.y * height as f32 - y).abs() < 1.5, "{corner:?}");
        }
    }
}
