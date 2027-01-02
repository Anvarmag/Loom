use crate::{Frame, Triangle, math::*};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default)]
pub struct MaterialPoint {
    pub world: [f32; 3],
    pub normal: [f32; 3],
    pub local: [f32; 3],
    pub local_normal: [f32; 3],
    pub color: [f32; 4],
    pub screen: [f32; 2],
}

pub trait MaterialShader: std::fmt::Debug + Send + Sync {
    fn cost(&self) -> f64;
    fn shade(&self, p: MaterialPoint) -> [f32; 4];
    fn shade_all(&self, points: &[MaterialPoint], colors: &mut [[f32; 4]]) {
        for (color, &p) in colors.iter_mut().zip(points) {
            *color = self.shade(p);
        }
    }
}

const ROOM: usize = 64;

#[derive(Default)]
pub(crate) struct Shades {
    colors: Vec<[u32; 4]>,
    waiting: Vec<Waiting>,
}

#[derive(Clone, Copy)]
struct Waiting {
    index: usize,
    x: usize,
    y: usize,
    pixel: usize,
    sample: usize,
}

impl Shades {
    pub fn bytes(&self) -> usize {
        self.colors.capacity() * size_of::<[u32; 4]>() + self.waiting.capacity() * size_of::<Waiting>()
    }

    #[inline]
    pub fn found(&self, frame: &Frame, i: usize, ids: [u32; 4], id: u32) -> Option<u32> {
        let colors = self.colors.get(i)?;
        frame.is_shaded_alone(id).then(|| colors[ids.iter().position(|&other| other == id).unwrap_or(0)])
    }
}

#[derive(Clone, Copy)]
struct Cell {
    miss: f32,
    depth: f32,
    index: u32,
    shares: [f32; 3],
}

#[derive(Clone, Copy, Default)]
struct Tone {
    normal: [f32; 3],
    color: [f32; 3],
    share: f32,
}

pub(crate) struct Samples {
    shift: usize,
    costs: [f64; 5],
    bounds: [usize; 4],
    columns: usize,
    cells: Vec<Option<Cell>>,
    rows: Vec<OnceLock<Vec<Tone>>>,
}

fn mix<const N: usize>([a, b, c]: [[f32; N]; 3], w: [f32; 3]) -> [f32; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w[1] + (c[i] - a[i]) * w[2])
}

fn middle(block: usize, shift: usize) -> usize {
    (block << shift) + (1 << shift) / 2
}

impl Samples {
    fn new(bounds: [usize; 4], costs: [f64; 5], shift: usize) -> Self {
        let [left, top, right, bottom] = bounds.map(|v| v >> shift);
        let (columns, rows) = if shift == 0 { (0, 0) } else { (right - left + 1, bottom - top + 1) };
        let cells = vec![None; columns * rows];
        Self { shift, costs, bounds, columns, cells, rows: std::iter::repeat_with(OnceLock::new).take(rows).collect() }
    }
}

impl Frame {
    pub(crate) fn sample_bytes(&self) -> usize {
        self.samples.capacity() * size_of::<Option<Samples>>()
            + self
                .samples
                .iter()
                .flatten()
                .map(|s| {
                    s.cells.capacity() * size_of::<Option<Cell>>()
                        + s.rows.capacity() * (size_of::<OnceLock<Vec<Tone>>>() + s.columns * size_of::<Tone>())
                })
                .sum::<usize>()
    }

    pub(crate) fn prepare_shaders(&mut self) {
        self.samples.clear();
        if !self.surfaces.iter().any(|s| s.shader.is_some()) {
            return;
        }
        let mut bounds = vec![([usize::MAX, usize::MAX, 0, 0], [0.; 5]); self.surfaces.len()];
        for t in &self.triangles {
            if self.surfaces[t.surface as usize].shader.is_none() {
                continue;
            }
            let (b, counts) = &mut bounds[t.surface as usize];
            b[0] = b[0].min(t.min_x);
            b[1] = b[1].min(t.min_y);
            b[2] = b[2].max(t.max_x);
            b[3] = b[3].max(t.max_y);
            let [a, b, c] = t.corners(self).map(|v| v.screen);
            let area =
                ((b[0] - a[0]) as f64 * (c[1] - a[1]) as f64 - (b[1] - a[1]) as f64 * (c[0] - a[0]) as f64).abs() * 0.5;
            for (k, sum) in counts.iter_mut().enumerate() {
                let cols = ((t.max_x >> k) - (t.min_x >> k) + 1) as f64;
                let rows = ((t.max_y >> k) - (t.min_y >> k) + 1) as f64;
                *sum += (cols * rows).min(area / (1 << (2 * k)) as f64 + 2. * (cols + rows));
            }
        }
        let mut budget = 1e8;
        let mut samples = self.no_samples();
        for (i, ([left, top, right, bottom], counts)) in bounds.into_iter().enumerate() {
            let Some(program) = self.surfaces[i].shader.as_ref() else { continue };
            if right < left || bottom < top {
                continue;
            }
            let mut costs = counts;
            for (shift, cost) in costs.iter_mut().enumerate() {
                let columns = (right >> shift) - (left >> shift) + 1;
                let rows = (bottom >> shift) - (top >> shift) + 1;
                if shift > 0 {
                    *cost = cost.min((columns * rows) as f64);
                }
                *cost *= program.cost();
            }
            // Keep an oversized material alive at its coarsest level. Dropping it
            // when no sampling level fits the remaining budget makes the whole
            // surface render as the flat fallback colour. A coarse first pass is
            // still useful, and `finer_bands` can refine it when budget permits.
            let shift = costs.iter().position(|&cost| cost <= budget).unwrap_or(costs.len() - 1);
            budget = (budget - costs[shift]).max(0.);
            samples[i] = Some(Samples::new([left, top, right, bottom], costs, shift));
        }
        self.find_faces(&mut samples);
        self.samples = samples;
    }

    pub(crate) fn finer_bands(&mut self) -> Option<(std::ops::Range<usize>, usize)> {
        if !self.samples.iter().flatten().any(|s| s.shift > 0) {
            return None;
        }
        let mut finer = self.no_samples();
        let mut order: Vec<_> = self.samples.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))).collect();
        order.sort_by(|(_, a), (_, b)| a.costs[0].total_cmp(&b.costs[0]));
        let mut work = order.iter().map(|(_, s)| s.costs[s.shift]).sum::<f64>();
        let mut start = usize::MAX;
        let mut end = 0;
        let mut changed = false;
        for (i, s) in order {
            start = start.min(s.bounds[1] / crate::BAND);
            end = end.max(s.bounds[3] / crate::BAND + 1);
            let held = s.costs[s.shift];
            if let Some(shift) = s.costs[..s.shift].iter().position(|cost| cost - held <= 6e9 - work) {
                work += s.costs[shift] - held;
                finer[i] = Some(Samples::new(s.bounds, s.costs, shift));
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        self.find_faces(&mut finer);
        for (old, new) in self.samples.iter_mut().zip(finer).filter(|(_, new)| new.is_some()) {
            *old = new;
        }
        let per_draw = ((end - start) as f64 * (1e8 / work).min(1.)) as usize;
        Some((start..end, per_draw.max(1)))
    }

    fn no_samples(&self) -> Vec<Option<Samples>> {
        std::iter::repeat_with(|| None).take(self.surfaces.len()).collect()
    }

    fn find_faces(&self, samples: &mut [Option<Samples>]) {
        if samples.iter().flatten().all(|s| s.shift == 0) {
            return;
        }
        for (index, t) in self.triangles[..self.first_panel].iter().enumerate() {
            let Some(s) = samples[t.surface as usize].as_mut().filter(|s| s.shift > 0) else { continue };
            let shift = s.shift;
            let (left, top) = (s.bounds[0] >> shift, s.bounds[1] >> shift);
            let half = ((1 << shift) + 1) as f32 / 2.;
            let reach: [f32; 3] = std::array::from_fn(|i| (t.weight_x[i].abs() + t.weight_y[i].abs()) * half);
            for row in t.min_y >> shift..=t.max_y >> shift {
                for column in t.min_x >> shift..=t.max_x >> shift {
                    let x = middle(column, shift) as f32 - t.min_x as f32;
                    let y = middle(row, shift) as f32 - t.min_y as f32;
                    let weights = t.weights(x, y);
                    if (0..3).any(|i| weights[i] < -reach[i]) {
                        continue;
                    }
                    let inside = weights.map(|w| w.max(0.));
                    let sum = inside[0] + inside[1] + inside[2];
                    let miss = weights.iter().map(|w| (-w).max(0.)).sum::<f32>() / sum.max(f32::MIN_POSITIVE);
                    let depth = t.depth[0] + t.depth[1] * (x + 0.5) + t.depth[2] * (y + 0.5);
                    let cell = &mut s.cells[(row - top) * s.columns + column - left];
                    if cell.is_none_or(|old| (miss, depth) < (old.miss, old.depth)) {
                        *cell = Some(Cell { miss, depth, index: index as u32, shares: shares(inside) });
                    }
                }
            }
        }
    }

    fn tones<'a>(&self, samples: &'a Samples, program: &dyn MaterialShader, row: usize) -> &'a [Tone] {
        samples.rows[row].get_or_init(|| {
            let [left, top, ..] = samples.bounds.map(|v| v >> samples.shift);
            let y = middle(top + row, samples.shift);
            let mut tones = vec![Tone::default(); samples.columns];
            let mut cells = samples.cells[row * samples.columns..].iter().take(samples.columns).enumerate().filter_map(|(x, cell)| Some((x, (*cell)?)));
            loop {
                let mut points = [MaterialPoint::default(); ROOM];
                let mut shaded = [[0.; 4]; ROOM];
                let mut columns = [0; ROOM];
                let mut count = 0;
                for (column, cell) in cells.by_ref().take(ROOM) {
                    let x = middle(left + column, samples.shift);
                    points[count] = self.material_point(&self.triangles[cell.index as usize], cell.shares, x, y);
                    columns[count] = column;
                    count += 1;
                }
                if count == 0 {
                    return tones;
                }
                program.shade_all(&points[..count], &mut shaded[..count]);
                for ((column, point), color) in columns.into_iter().zip(points).zip(shaded).take(count) {
                    tones[column] = Tone { normal: unit(point.normal), color: xyz(color).map(|v| v.max(0.).clamp(0., 1.)), share: 1. };
                }
            }
        })
    }

    fn smooth(&self, samples: &Samples, program: &dyn MaterialShader, t: &Triangle, x: usize, y: usize) -> u32 {
        let [left, top, ..] = samples.bounds.map(|v| v >> samples.shift);
        let size = (1 << samples.shift) as f32;
        let place = |v: usize, first: usize| {
            let at = (v as f32 - size / 2.) / size - first as f32;
            (at.floor() as isize, at - at.floor())
        };
        let ((column, across), (row, down)) = (place(x, left), place(y, top));
        let normal = unit(mix(t.corners(self).map(|p| p.normal), shares(t.weight_at(x, y))));
        let (mut color, mut sum) = ([0.; 3], 0.);
        for (row, down) in [(row, 1. - down), (row + 1, down)] {
            if !(0..samples.rows.len() as isize).contains(&row) {
                continue;
            }
            let tones = self.tones(samples, program, row as usize);
            for (column, across) in [(column, 1. - across), (column + 1, across)] {
                let Some(tone) = usize::try_from(column).ok().and_then(|column| tones.get(column)) else { continue };
                let alike = dot(normal, tone.normal).max(0.).powi(16) + 1e-4;
                let share = tone.share * across * down * alike;
                color = add(color, scale(tone.color, share));
                sum += share;
            }
        }
        if sum == 0. {
            return self.shade_pixel(program, t, x, y);
        }
        pack(scale(color, 1. / sum))
    }

    fn shade_pixel(&self, program: &dyn MaterialShader, t: &Triangle, x: usize, y: usize) -> u32 {
        pack(xyz(program.shade(self.material_point(t, shares(t.weight_at(x, y)), x, y))))
    }

    fn is_shaded_alone(&self, id: u32) -> bool {
        let Some(t) = self.triangles.get((id as usize).wrapping_sub(1)) else { return false };
        matches!(&self.samples[t.surface as usize], Some(samples) if samples.shift == 0)
    }

    fn wait(&self, shades: &mut Shades, index: usize, (x, y): (usize, usize), pixel: usize, sample: usize) {
        if shades.waiting.len() == ROOM {
            self.settle(shades);
        }
        shades.waiting.push(Waiting { index, x, y, pixel, sample });
    }

    fn settle(&self, shades: &mut Shades) {
        let Shades { colors, waiting } = shades;
        while let Some(first) = waiting.first() {
            let surface = self.triangles[first.index].surface;
            let is_next = |w: &Waiting| self.triangles[w.index].surface == surface;
            let mut points = [MaterialPoint::default(); ROOM];
            let mut shaded = [[0.; 4]; ROOM];
            let mut count = 0;
            for w in waiting.iter().filter(|w| is_next(w)) {
                let t = &self.triangles[w.index];
                points[count] = self.material_point(t, shares(t.weight_at(w.x, w.y)), w.x, w.y);
                count += 1;
            }
            if let Some(program) = &self.surfaces[surface as usize].shader {
                program.shade_all(&points[..count], &mut shaded[..count]);
            }
            for (w, color) in waiting.iter().filter(|w| is_next(w)).zip(shaded) {
                colors[w.pixel][w.sample] = pack(xyz(color));
            }
            waiting.retain(|w| !is_next(w));
        }
    }

    pub(crate) fn prime_shaders(&self, owners: &[[u32; 4]], top: usize, shades: &mut Shades) {
        shades.colors.clear();
        if !self.samples.iter().flatten().any(|s| s.shift == 0) {
            return;
        }
        shades.colors.resize(owners.len(), [0; 4]);
        for (i, ids) in owners.iter().enumerate() {
            for (sample, &id) in ids.iter().enumerate() {
                if !ids[..sample].contains(&id) && self.is_shaded_alone(id) {
                    self.wait(shades, id as usize - 1, (i % self.width, top + i / self.width), i, sample);
                }
            }
        }
        self.settle(shades);
    }

    fn material_point(&self, t: &Triangle, w: [f32; 3], x: usize, y: usize) -> MaterialPoint {
        let v = t.corners(self);
        MaterialPoint {
            world: mix(v.map(|p| p.world), w),
            normal: mix(v.map(|p| p.normal), w),
            local: mix(v.map(|p| p.local), w),
            local_normal: mix(v.map(|p| p.local_normal), w),
            color: mix(v.map(|p| p.color), w),
            screen: [(x as f32 + 0.5) / self.width as f32, (y as f32 + 0.5) / self.height as f32],
        }
    }

    pub(crate) fn shader_color(&self, t: &Triangle, x: usize, y: usize) -> Option<u32> {
        let i = t.surface as usize;
        let program = self.surfaces[i].shader.as_deref()?;
        let samples = self.samples.get(i)?.as_ref()?;
        if samples.shift == 0 {
            return Some(self.shade_pixel(program, t, x, y));
        }
        Some(self.smooth(samples, program, t, x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Projected, Surface, Triangle, geometry::Edge, geometry::Face};
    use std::sync::Arc;

    #[derive(Debug)]
    struct ExpensiveShader;

    impl MaterialShader for ExpensiveShader {
        fn cost(&self) -> f64 {
            1e12
        }

        fn shade(&self, _point: MaterialPoint) -> [f32; 4] {
            [1., 0., 0., 1.]
        }
    }

    #[test]
    fn oversized_shader_keeps_a_coarse_pass() {
        let mut frame = Frame::default();
        frame.width = 800;
        frame.height = 800;
        frame.surfaces.push(Surface { shader: Some(Arc::new(ExpensiveShader)), ..Surface::default() });
        frame.vertices = vec![
            Projected { screen: [0., 0., 0., 1.], ..Projected::default() },
            Projected { screen: [800., 0., 0., 1.], ..Projected::default() },
            Projected { screen: [0., 800., 0., 1.], ..Projected::default() },
        ];
        let face = Face {
            even: None,
            min_x: 0,
            max_x: 799,
            min_y: 0,
            max_y: 799,
            edges: [
                Edge::new([0., 0.], [800., 0.]),
                Edge::new([800., 0.], [0., 800.]),
                Edge::new([0., 800.], [0., 0.]),
            ],
            depth: [0., 0., 0.],
        };
        frame.triangles.push(Triangle {
            vertices: [0, 1, 2],
            surface: 0,
            face,
            turned: false,
            fog_base: None,
            weight: [0.; 3],
            weight_x: [0.; 3],
            weight_y: [0.; 3],
        });

        frame.first_panel = 1;
        frame.prepare_shaders();

        let samples = frame.samples[0].as_ref().expect("oversized shader must remain active");
        assert!(samples.shift > 0, "the first pass should be coarse when the budget is exhausted");
    }
}
