//! The AUTHORED text HUD (not a game effect), shared by the map viewer (map-viewer) and d2r-client: frame timing
//! and status text drawn over the presented frame with a built-in 5x7 bitmap font. It runs after the frame (and the
//! overlay UI) has been drawn to the swapchain image. clientui (2026-11-28): moved unchanged from the viewer's
//! `overlay.rs` into this crate so both binaries draw the same HUD; the viewer's module re-exports it. The CPU parts
//! (markup, styles, cell words) build without the `gpu` feature; [`Hud`] needs it.
//! Key tokens written as `{KEY}` are drawn in a
//! second colour on a keycap backing; see [`parse_markup`]. H toggles the HUD as before.
//! Titles and values in two colours, and a red `|`
//! between fields where the row builders put two spaces; see [`style_line`]. COLS 112 -> 124 for
//! the separators (one more cell per field).
pub const COLS: usize = 124;
pub const ROWS: usize = 16; // 921: DLSS NR state row; skills HOOK: skill bar row (play: 5 + EXP + NR + skill); video HOOK: REC row while recording
/// ROWS 9 -> 16. With
/// --play the rows before REC are 5 + EXP + monster spawn (monster) + NR + skill bar = 9, so the REC
/// row (and the weapon and castbg rows after it) fell past `take(ROWS)`. ROWS is now the text
/// capacity; the backing box is `MIN_ROWS` tall as before and grows with the rows in use (AUTHORED).
pub const MIN_ROWS: usize = 9;
/// Rows drawn for `n` lines (the backing box height): at least MIN_ROWS, at most ROWS.
pub fn rows_drawn(n: usize) -> usize {
    n.clamp(MIN_ROWS, ROWS)
}
const SCALE: u32 = 2;
const ORIGIN: u32 = 12;

/// HUD text cell under a client-space pointer, using the same geometry as the text pass.
pub fn text_cell(px: [i32; 2]) -> Option<[usize; 2]> {
    let inset = (ORIGIN + 4 * SCALE) as i32;
    let [x, y] = px.map(|p| p.checked_sub(inset).and_then(|n| u32::try_from(n).ok()));
    let col = (x? / (6 * SCALE)) as usize;
    let row = (y? / (9 * SCALE)) as usize;
    (col < COLS && row < ROWS).then_some([col, row])
}

/// 5x7 glyphs, rows top to bottom, '#' = set.
const FONT: &[(char, [&str; 7])] = &[
    ('0', [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."]),
    ('1', ["..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."]),
    ('2', [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"]),
    ('3', ["####.", "....#", "....#", ".###.", "....#", "....#", "####."]),
    ('4', ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."]),
    ('5', ["#####", "#....", "####.", "....#", "....#", "#...#", ".###."]),
    ('6', [".###.", "#....", "#....", "####.", "#...#", "#...#", ".###."]),
    ('7', ["#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."]),
    ('8', [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."]),
    ('9', [".###.", "#...#", "#...#", ".####", "....#", "....#", ".###."]),
    ('A', [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"]),
    ('B', ["####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."]),
    ('C', [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."]),
    ('D', ["####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####."]),
    ('E', ["#####", "#....", "#....", "####.", "#....", "#....", "#####"]),
    ('F', ["#####", "#....", "#....", "####.", "#....", "#....", "#...."]),
    ('G', [".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####"]),
    ('H', ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"]),
    ('I', [".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."]),
    ('J', ["..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."]),
    ('K', ["#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#"]),
    ('L', ["#....", "#....", "#....", "#....", "#....", "#....", "#####"]),
    ('M', ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"]),
    ('N', ["#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#"]),
    ('O', [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."]),
    ('P', ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."]),
    ('Q', [".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#"]),
    ('R', ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"]),
    ('S', [".####", "#....", "#....", ".###.", "....#", "....#", "####."]),
    ('T', ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."]),
    ('U', ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."]),
    ('V', ["#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."]),
    ('W', ["#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#."]),
    ('X', ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"]),
    ('Y', ["#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."]),
    ('Z', ["#####", "....#", "...#.", "..#..", ".#...", "#....", "#####"]),
    ('.', [".....", ".....", ".....", ".....", ".....", ".##..", ".##.."]),
    (',', [".....", ".....", ".....", ".....", ".##..", "..#..", ".#..."]),
    (':', [".....", ".##..", ".##..", ".....", ".##..", ".##..", "....."]),
    ('-', [".....", ".....", ".....", "#####", ".....", ".....", "....."]),
    ('+', [".....", "..#..", "..#..", "#####", "..#..", "..#..", "....."]),
    ('/', [".....", "....#", "...#.", "..#..", ".#...", "#....", "....."]),
    ('(', ["...#.", "..#..", ".#...", ".#...", ".#...", "..#..", "...#."]),
    (')', [".#...", "..#..", "...#.", "...#.", "...#.", "..#..", ".#..."]),
    ('=', [".....", ".....", "#####", ".....", "#####", ".....", "....."]),
    ('%', ["##..#", "##..#", "...#.", "..#..", ".#...", "#..##", "#..##"]),
    ('|', ["..#..", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."]),
    ('_', [".....", ".....", ".....", ".....", ".....", ".....", "#####"]),
    ('>', [".#...", "..#..", "...#.", "....#", "...#.", "..#..", ".#..."]),
    ('<', ["...#.", "..#..", ".#...", "#....", ".#...", "..#..", "...#."]),
];

pub fn glyph_bits(c: char) -> u64 {
    FONT.iter().find(|(g, _)| *g == c).map_or(0, |(_, rows)| {
        let mut b = 0u64;
        for (r, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                if ch == '#' {
                    b |= 1 << (r * 5 + x);
                }
            }
        }
        b
    })
}

/// hudkeys AUTHORED HUD markup: `{KEY}` draws KEY in the key colour on a keycap; the braces take
/// no cell. A `{` without a later `}` stays a literal character (the font has no brace glyph, so it
/// draws blank as before); a stray `}` likewise. Returns each shown character with its key flag.
pub fn parse_markup(line: &str) -> Vec<(char, bool)> {
    let cs: Vec<char> = line.chars().collect();
    let mut out = Vec::with_capacity(cs.len());
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '{' {
            if let Some(n) = cs[i + 1..].iter().position(|&c| c == '}') {
                out.extend(cs[i + 1..i + 1 + n].iter().map(|&c| (c, true)));
                i += n + 2;
                continue;
            }
        }
        out.push((cs[i], false));
        i += 1;
    }
    out
}

/// Marks key tokens in a line built elsewhere (NR and skill rows). Each pair is
/// `(context, key)`: the first occurrence of `context` gets its `key` substring wrapped in `{}`.
/// A context that is not found leaves the line unchanged (plain text, never an error).
pub fn mark_keys(line: &str, marks: &[(&str, &str)]) -> String {
    let mut s = line.to_string();
    for (context, key) in marks {
        let (Some(at), Some(k)) = (s.find(context), context.find(key)) else { continue };
        let (a, b) = (at + k, at + k + key.len());
        s = format!("{}{{{}}}{}", &s[..a], &s[a..b], &s[b..]);
    }
    s
}

/// How a HUD cell is coloured (AUTHORED, see the shader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Field names and descriptions ("FPS", "POS", "RUN", "(AUTHORED)").
    Title,
    /// Measured or chosen values ("60.0", "Sorceress", "Fire Bolt", "dawn1", "OFF").
    Value,
    /// `{KEY}` tokens (keycap).
    Key,
    /// The red `|` between fields.
    Sep,
}

/// Upper-case words that are values although they hold no digit and no lower-case letter; each counts
/// as a value only as the last word of its field or right before a word that opens a bracket, so
/// "ON" in "ON GROUND 5" stays a title while "188A OFF" and "LIVE (K STOP)" read as values.
const VALUE_WORDS: &[&str] = &["ON", "OFF", "INF", "VSYNC", "CLAMPED", "LIVE", "OFFLINE", "SOURCE"];

/// hudsep AUTHORED HUD rule (no source values). The row builders write fields separated by two
/// or more spaces and words inside a field by one space; text is styled before upper-casing, so
/// case still tells names from values. A run of two or more spaces between fields becomes " | " with
/// a red bar (runs at the line's start or end are dropped). Inside a field a word is a value when it
/// holds a digit or a lower-case letter, follows a word ending in ':' (the rest of the field), or is
/// a [`VALUE_WORDS`] entry in value position; other words are titles. `{KEY}` cells stay keys.
pub fn style_line(line: &str) -> Vec<(char, Style)> {
    let cells = parse_markup(line);
    // fields: split at runs of >= 2 spaces outside key tokens
    let mut fields: Vec<&[(char, bool)]> = Vec::new();
    let (mut i, mut start) = (0, 0);
    while i < cells.len() {
        if cells[i] == (' ', false) {
            let n = cells[i..].iter().take_while(|c| **c == (' ', false)).count();
            if n >= 2 {
                if i > start {
                    fields.push(&cells[start..i]);
                }
                start = i + n;
            }
            i += n;
        } else {
            i += 1;
        }
    }
    if start < cells.len() {
        fields.push(&cells[start..]);
    }
    let mut out = Vec::with_capacity(cells.len() + 2 * fields.len());
    for (f, field) in fields.iter().enumerate() {
        if f > 0 {
            out.extend([(' ', Style::Title), ('|', Style::Sep), (' ', Style::Title)]);
        }
        let words: Vec<&[(char, bool)]> = field.split(|c| *c == (' ', false)).collect();
        let mut after_colon = false;
        for (w, word) in words.iter().enumerate() {
            if w > 0 {
                out.push((' ', Style::Title));
            }
            let text: String = word.iter().filter(|c| !c.1).map(|c| c.0).collect();
            let bare = text.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            let next_opens = words.get(w + 1).is_some_and(|n| n.first().is_some_and(|c| c.0 == '('));
            let value = after_colon
                || text.chars().any(|c| c.is_ascii_digit() || c.is_lowercase())
                || (VALUE_WORDS.contains(&bare) && (w + 1 == words.len() || next_opens));
            if text.ends_with(':') {
                after_colon = true;
            }
            let s = if value { Style::Value } else { Style::Title };
            out.extend(word.iter().map(|&(ch, key)| (ch, if key { Style::Key } else { s })));
        }
    }
    out
}

/// Bit 31 of a cell's second word: the cell is part of a `{KEY}` token (glyph bits use 0..=34).
const KEY_FLAG: u32 = 1 << 31;
/// Bit 30 = value cell, bit 29 = red field separator.
const VALUE_FLAG: u32 = 1 << 30;
const SEP_FLAG: u32 = 1 << 29;

/// The HUD text buffer: two words per cell (glyph bits 0..31, glyph bits 32..34 | style flags).
pub fn cell_words(lines: &[String]) -> Vec<u32> {
    let mut words = vec![0u32; COLS * ROWS * 2];
    for (r, line) in lines.iter().take(ROWS).enumerate() {
        for (c, (ch, style)) in style_line(line).into_iter().take(COLS).enumerate() {
            let b = glyph_bits(ch.to_ascii_uppercase());
            let flag = match style {
                Style::Title => 0,
                Style::Value => VALUE_FLAG,
                Style::Key => KEY_FLAG,
                Style::Sep => SEP_FLAG,
            };
            words[(r * COLS + c) * 2] = b as u32;
            words[(r * COLS + c) * 2 + 1] = (b >> 32) as u32 | flag;
        }
    }
    words
}

/// Key marks for the NR row (nr.rs `hud_line`: "...  N TOGGLE").
pub const NR_KEYS: &[(&str, &str)] = &[("  N TOGGLE", "N"), ("  P PRESET", "P"), ("  L STYLE", "L")]; // P, L
/// Key marks for the skill row (d2r-game skills `hud_line`: "AVATAR .. (V)  SKILL .. (1-8 UP/DOWN) .. RMB CAST").
/// bar's row adds "WHEEL" after "(1-8 UP/DOWN)"; its context is read after UP/DOWN got its braces.
pub const SKILL_KEYS: &[(&str, &str)] = &[("(V)", "V"), ("(1-8 ", "1-8"), (" UP/DOWN)", "UP/DOWN"), ("}) WHEEL", "WHEEL"), ("RMB CAST", "RMB")];

#[cfg(feature = "gpu")]
const WGSL: &str = r#"
struct Hud { origin: vec2<u32>, cols: u32, rows: u32, scale: u32, visible: u32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var<uniform> hud: Hud;
@group(0) @binding(1) var<storage, read> text: array<vec2<u32>>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    if (hud.visible == 0u) { discard; }
    let px = vec2<u32>(pos.xy);
    let cell = vec2<u32>(6u, 9u) * hud.scale;
    let pad = 4u * hud.scale;
    if (px.x < hud.origin.x || px.y < hud.origin.y) { discard; }
    let rel = px - hud.origin;
    let size = vec2<u32>(hud.cols, hud.rows) * cell + vec2<u32>(2u * pad);
    if (rel.x >= size.x || rel.y >= size.y) { discard; }
    // Authored HUD colours use 0.80 backing alpha. Key cells
    // (bit 31 of the cell's second word, set by `{KEY}` markup) draw cyan text on a dark blue keycap.
    // Use light grey titles, gold values and
    // red field separators (bit 29). Contrast against black is about 10:1 for titles, values
    // about 16:1, separators about 6:1, keys about 14:1 on their keycap.
    let back = vec4<f32>(0.0, 0.0, 0.0, 0.80);
    if (rel.x < pad || rel.y < pad) { return back; }
    let t = rel - vec2<u32>(pad);
    let c = t / cell;
    if (c.x >= hud.cols || c.y >= hud.rows) { return back; }
    let g = text[c.y * hud.cols + c.x];
    let in_cell = (t % cell) / hud.scale;
    let key = (g.y >> 31u) & 1u;
    let value = (g.y >> 30u) & 1u;
    let sep = (g.y >> 29u) & 1u;
    var bg = back;
    if (key == 1u && in_cell.y < 8u) { bg = vec4<f32>(0.05, 0.16, 0.26, 0.95); }
    if (in_cell.x >= 5u || in_cell.y >= 7u) { return bg; }
    let bit = in_cell.y * 5u + in_cell.x;
    var on = 0u;
    if (bit < 32u) { on = (g.x >> bit) & 1u; } else { on = (g.y >> (bit - 32u)) & 1u; }
    if (on == 1u && key == 1u) { return vec4<f32>(0.42, 0.93, 1.0, 1.0); }
    if (on == 1u && sep == 1u) { return vec4<f32>(1.0, 0.27, 0.22, 1.0); }
    if (on == 1u && value == 1u) { return vec4<f32>(1.0, 0.86, 0.42, 1.0); }
    if (on == 1u) { return vec4<f32>(0.74, 0.78, 0.84, 1.0); }
    return bg;
}
"#;

#[cfg(feature = "gpu")]
static OVERFLOW_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "gpu")]
pub struct Hud {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    text: wgpu::Buffer,
    pub visible: bool,
}
#[cfg(feature = "gpu")]
impl Hud {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("906 HUD (authored)"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("906 HUD uniform"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let text = device.create_buffer(&wgpu::BufferDescriptor { label: Some("906 HUD text"), size: (COLS * ROWS * 8) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("906 HUD"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("906 HUD"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: text.as_entire_binding() }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("906 HUD"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("906 HUD (authored)"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, bind, uniform, text, visible: true }
    }
    /// H key (AUTHORED HUD toggle). orbfly B8: every toggle prints one console line, so a
    /// user log shows whether the HUD was hidden by H (the only path that hides it).
    pub fn toggle(&mut self, frame: u64) {
        self.visible = !self.visible;
        println!("906 HUD {} (H key) at frame {frame}", if self.visible { "shown" } else { "hidden" });
    }
    pub fn write(&self, queue: &wgpu::Queue, lines: &[String]) {
        if lines.len() > ROWS && !OVERFLOW_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            // A row past the capacity is not drawn; say so once instead of losing it silently.
            println!("906 HUD: {} rows, {} drawn (overlay ROWS); not drawn: {:?}", lines.len(), ROWS, &lines[ROWS..]);
        }
        let words = cell_words(lines);
        queue.write_buffer(&self.text, 0, bytemuck::cast_slice(&words));
        let u = [ORIGIN, ORIGIN, COLS as u32, rows_drawn(lines.len()) as u32, SCALE, self.visible as u32, 0, 0]; // Box height = rows in use
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&u));
    }
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("906 HUD (authored)"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_glyph_is_5x7() {
        for (c, rows) in super::FONT {
            assert!(rows.iter().all(|r| r.len() == 5), "{c}");
        }
        assert_ne!(super::glyph_bits('A'), 0);
        assert_eq!(super::glyph_bits(' '), 0);
    }

    /// hudkeys CPU test: markup parser, key marks on the real row texts, cell flags.
    #[test]
    fn key_markup() {
        use super::*;
        let p = parse_markup("{WASD} RUN  {H} HUD");
        let s: String = p.iter().map(|c| c.0).collect();
        assert_eq!(s, "WASD RUN  H HUD");
        let keys: String = p.iter().map(|c| if c.1 { 'k' } else { '.' }).collect();
        assert_eq!(keys, "kkkk......k....");
        // unmatched braces stay literal, empty key is nothing
        assert_eq!(parse_markup("A{B").iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(), vec![('A', false), ('{', false), ('B', false)]);
        assert_eq!(parse_markup("A}B{}C").iter().map(|c| c.0).collect::<String>(), "A}BC");
        // NR and skill rows as their builders write them today
        assert_eq!(mark_keys("DLSS 5 NEURAL RENDERING (NGX FEATURE 18) 188A OFF  VK  N TOGGLE", NR_KEYS), "DLSS 5 NEURAL RENDERING (NGX FEATURE 18) 188A OFF  VK  {N} TOGGLE");
        assert_eq!(mark_keys("DLSS 5 NEURAL RENDERING UNAVAILABLE: NO DRIVER", NR_KEYS), "DLSS 5 NEURAL RENDERING UNAVAILABLE: NO DRIVER");
        assert_eq!(
            mark_keys("AVATAR Sorceress (V)  SKILL Fire Bolt (36) 1/9 (1-8 UP/DOWN)  skillicon 2 SOURCE  RMB CAST", SKILL_KEYS),
            "AVATAR Sorceress ({V})  SKILL Fire Bolt (36) 1/9 ({1-8} {UP/DOWN})  skillicon 2 SOURCE  {RMB} CAST"
        );
        assert_eq!(mark_keys("AVATAR Diablo (V)  NO SKILLS", SKILL_KEYS), "AVATAR Diablo ({V})  NO SKILLS");
        // cell words: flag on key cells only, glyphs unchanged, braces take no cell
        let w = cell_words(&["{H} HUD".to_string()]);
        assert_eq!(w[0], glyph_bits('H') as u32);
        assert_eq!(w[1], (glyph_bits('H') >> 32) as u32 | KEY_FLAG);
        assert_eq!(w[2 * 2], glyph_bits('H') as u32);
        assert_eq!(w[2 * 2 + 1] & KEY_FLAG, 0);
        assert!(FONT.iter().all(|(c, _)| glyph_bits(*c) >> 35 == 0), "glyph bits must stay below the key flag");
    }

    fn styles(line: &str) -> (String, String) {
        let s = super::style_line(line);
        let text = s.iter().map(|c| c.0).collect();
        let kinds = s.iter().map(|c| match c.1 { super::Style::Title => 't', super::Style::Value => 'v', super::Style::Key => 'k', super::Style::Sep => '|' }).collect();
        (text, kinds)
    }

    /// Style of the first cell of `w` in a styled line.
    fn at(t: &str, k: &str, w: &str) -> char {
        k.chars().nth(t.find(w).unwrap_or_else(|| panic!("{w} not in {t}"))).unwrap()
    }

    /// hudsep CPU test: field separators and title/value classes on the real row texts.
    #[test]
    fn title_value_fields() {
        use super::*;
        let (t, k) = styles("MAP VIEWER 906  1920X1080 VSYNC  60.0 FPS  TIME dawn1 0.25");
        assert_eq!(t, "MAP VIEWER 906 | 1920X1080 VSYNC | 60.0 FPS | TIME dawn1 0.25");
        // One kind per character of `t` (61): the former expectation was 59 long (" 60.0 FPS " and
        // " TIME dawn1 0.25" each one short), so this assertion failed since hudsep.
        assert_eq!(k.len(), t.len());
        assert_eq!(k, "tttttttttttvvvt|tvvvvvvvvvtvvvvvt|tvvvvttttt|ttttttvvvvvtvvvv");
        // keys row: keycaps kept, descriptions are titles, double spaces -> red bars
        let (t, k) = styles("{WASD} RUN  {LEFT CLICK/HOLD} WALK  {H} HUD");
        assert_eq!(t, "WASD RUN | LEFT CLICK/HOLD WALK | H HUD");
        assert_eq!(k, "kkkkttttt|tkkkkkkkkkkkkkkktttttt|tktttt");
        // ON / OFF only in value position; skill row with mixed-case names and the WHEEL key
        let row = mark_keys("AVATAR Sorceress (V)  SKILL Fire Bolt (36) 1/9 (1-8 UP/DOWN) WHEEL  sorceress_skillicon 2 SOURCE  RMB CAST", SKILL_KEYS);
        assert_eq!(row, "AVATAR Sorceress ({V})  SKILL Fire Bolt (36) 1/9 ({1-8} {UP/DOWN}) {WHEEL}  sorceress_skillicon 2 SOURCE  {RMB} CAST");
        let (t, k) = styles(&row);
        assert_eq!(t, "AVATAR Sorceress (V) | SKILL Fire Bolt (36) 1/9 (1-8 UP/DOWN) WHEEL | sorceress_skillicon 2 SOURCE | RMB CAST");
        let a = |w: &str| at(&t, &k, w);
        assert_eq!((a("AVATAR"), a("Sorceress"), a("V)"), a("SKILL"), a("Fire"), a("Bolt"), a("(36)"), a("1/9")), ('t', 'v', 'k', 't', 'v', 'v', 'v', 'v'));
        assert_eq!((a("WHEEL"), a("SOURCE"), a("RMB"), a("CAST")), ('k', 'v', 'k', 't'));
        let (t, k) = styles("EXP 12.5  ORBS PICKED 3  ON GROUND 2  ON FOOT");
        let a = |w: &str| at(&t, &k, w);
        assert_eq!((a("EXP"), a("12.5"), a("ON GROUND"), a("2 |"), a("ON FOOT")), ('t', 'v', 't', 'v', 't'));
        let (t, k) = styles("DLSS 5 NEURAL RENDERING (NGX FEATURE 18) 188A OFF  vulkan  {N} TOGGLE");
        let a = |w: &str| at(&t, &k, w);
        assert_eq!((a("DLSS"), a("5 "), a("NEURAL"), a("188A"), a("OFF"), a("vulkan"), a("N TOGGLE"), a("TOGGLE")), ('t', 'v', 't', 'v', 'v', 'v', 'k', 't'));
        let (t, k) = styles("DLSS 5 NEURAL RENDERING UNAVAILABLE: NO DRIVER");
        // The space between two value words is a title cell (as " 1920X1080 VSYNC" above); the former
        // expectation counted it as a value cell.
        assert_eq!(&k[t.find("NO DRIVER").unwrap()..], "vvtvvvvvv");
        let (t, k) = styles("REC LIVE (K STOP)  CAPTURED 10 DROPPED 0");
        let a = |w: &str| at(&t, &k, w);
        assert_eq!((a("REC"), a("LIVE"), a("(K"), a("STOP"), a("CAPTURED"), a("10")), ('t', 'v', 't', 't', 't', 'v'));
        // cell flags: separator and value bits, glyphs upper-cased
        let w = cell_words(&["POS 1.5  YAW x".to_string()]);
        assert_eq!(w[1] & (KEY_FLAG | VALUE_FLAG | SEP_FLAG), 0);
        assert_eq!(w[4 * 2 + 1] & VALUE_FLAG, VALUE_FLAG);
        assert_eq!(w[8 * 2 + 1] & SEP_FLAG, SEP_FLAG);
        assert_eq!(w[8 * 2], glyph_bits('|') as u32);
        assert_eq!(w[14 * 2], glyph_bits('X') as u32);
        assert_eq!(w[14 * 2 + 1] & VALUE_FLAG, VALUE_FLAG);
    }

    /// rechud CPU test: the --play row set plus REC, the weapon and castbg rows all get
    /// cells (REC was row 10 behind ROWS 9); the box is 9 rows tall below that and grows above it.
    #[test]
    fn rechud_rec_row_after_nine_play_rows_is_drawn() {
        use super::*;
        let mut lines: Vec<String> = (0..9).map(|i| format!("ROW {i}")).collect();
        lines.push("REC LIVE H264_NVENC (K STOP)  CAPTURED 10 DROPPED 0".into());
        lines.push("WEAPON {G} STAFF 0/3  CLASS STF".into());
        lines.push("SKILL EFFECTS ARE BEING PREPARED 40%".into());
        let w = cell_words(&lines);
        let row = |r: usize| (0..COLS).filter(|c| w[(r * COLS + c) * 2] != 0).count();
        assert!(row(9) > 0 && row(10) > 0 && row(11) > 0, "REC / weapon / castbg rows have no cells");
        assert_eq!(w[9 * COLS * 2], glyph_bits('R') as u32);
        assert_eq!((rows_drawn(0), rows_drawn(9), rows_drawn(12), rows_drawn(40)), (MIN_ROWS, 9, 12, ROWS));
    }
}
