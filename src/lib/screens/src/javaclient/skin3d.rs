//! Software 3D player renderer for the Skins page.
//!
//! The Minecraft player model (head + body + arms + legs, each with an
//! optional overlay layer) is rasterized to an RGBA buffer with the selected
//! 64x64 skin texture applied: depth-tested box rendering,
//! nearest-neighbour sampling and directional face shading. The buffer is
//! wrapped in a GPUI `RenderImage` and shown through `img()`, giving a real
//! 3D player preview that reflects any skin PNG.
//!
//! Coordinate system: 1 unit = 1 Minecraft skin pixel. Y is up, the origin is
//! between the feet, and the player faces +Z.

use std::path::Path;
use std::sync::Arc;

use gpui_kit::*;

use super::skins::SkinPreset;

// ─── Skin texture ──────────────────────────────────────────────────────────

/// A decoded skin: RGBA pixels plus dimensions.
pub(super) struct SkinTexture {
    pub width: u32,
    pub height: u32,
    /// Texture texels per 64x64-skin pixel (1 for a 64x64 skin, 2 for a
    /// 128x128 HD skin, …). UVs are always expressed in 64x64 skin pixels.
    pub scale: f32,
    /// Slim (3px) arm model, as used by Alex.
    pub slim: bool,
    pub pixels: Vec<[u8; 4]>,
}

impl SkinTexture {
    fn blank_64() -> Self {
        Self {
            width: 64,
            height: 64,
            scale: 1.0,
            slim: false,
            pixels: vec![[0, 0, 0, 0]; 64 * 64],
        }
    }

    #[cfg(test)]
    #[inline]
    fn put(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize] = rgba;
        }
    }

    /// Sample the texture inside one face rectangle. `u`/`v` are in 64x64
    /// skin pixels; clamping to the rectangle stops neighbouring texture
    /// regions bleeding into the edge of a face.
    #[inline]
    fn sample_rect(&self, u: f32, v: f32, rect: (u32, u32, u32, u32)) -> [u8; 4] {
        let s = self.scale;
        let (rx, ry, rw, rh) = rect;
        let min_x = (rx as f32 * s) as i64;
        let max_x = (((rx + rw) as f32 * s).ceil() as i64 - 1).max(min_x);
        let min_y = (ry as f32 * s) as i64;
        let max_y = (((ry + rh) as f32 * s).ceil() as i64 - 1).max(min_y);
        // Texel `i` covers `[i, i + 1)`: `floor` gives every texel of a face
        // the same width on the model. (`round` centred texels on whole
        // numbers, so the first and last column and row of every face came
        // out half as wide as the rest — the whole texture sat half a
        // pixel toward the face's top-left corner.)
        let x = ((u * s).floor() as i64)
            .clamp(min_x, max_x)
            .clamp(0, self.width as i64 - 1) as usize;
        let y = ((v * s).floor() as i64)
            .clamp(min_y, max_y)
            .clamp(0, self.height as i64 - 1) as usize;
        self.pixels[y * self.width as usize + x]
    }

    /// Decode a skin PNG. Accepts the standard 64x64 / legacy 64x32 layouts
    /// and their HD multiples (128x128, 128x64, …). Legacy skins are upgraded
    /// by mirroring the right limbs into the left-limb slots.
    pub fn from_png(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        Self::decode(&bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w < 64 || w % 64 != 0 {
            return None;
        }
        let s = w / 64;
        if h != 32 * s && h != 64 * s {
            return None;
        }
        let out_h = 64 * s;
        let mut tex = Self {
            width: w,
            height: out_h,
            scale: s as f32,
            slim: false,
            pixels: vec![[0, 0, 0, 0]; (w * out_h) as usize],
        };
        // The head + hat + body + right arm + right leg sit at identical
        // coordinates in both layouts, so copy the shared top half as-is.
        let copy_h = h.min(out_h);
        for y in 0..copy_h {
            for x in 0..w {
                tex.pixels[(y * w + x) as usize] = rgba.get_pixel(x, y).0;
            }
        }
        if h == 32 * s {
            // right arm faces: top, bottom, right, front, left, back
            tex.mirror_limb_scaled(
                [
                    (44, 16, 4, 4),
                    (48, 16, 4, 4),
                    (40, 20, 4, 12),
                    (44, 20, 4, 12),
                    (48, 20, 4, 12),
                    (52, 20, 4, 12),
                ],
                // left arm faces
                [
                    (36, 48, 4, 4),
                    (40, 48, 4, 4),
                    (40, 52, 4, 12),
                    (36, 52, 4, 12),
                    (32, 52, 4, 12),
                    (44, 52, 4, 12),
                ],
                s,
            );
            tex.mirror_limb_scaled(
                // right leg faces
                [
                    (4, 16, 4, 4),
                    (8, 16, 4, 4),
                    (0, 20, 4, 12),
                    (4, 20, 4, 12),
                    (8, 20, 4, 12),
                    (12, 20, 4, 12),
                ],
                // left leg faces
                [
                    (20, 48, 4, 4),
                    (24, 48, 4, 4),
                    (24, 52, 4, 12),
                    (20, 52, 4, 12),
                    (16, 52, 4, 12),
                    (28, 52, 4, 12),
                ],
                s,
            );
        }
        Some(tex)
    }

    /// Copy a right limb's six faces into the left limb's slots, each
    /// rectangle mirrored horizontally (the standard 64x32 -> 64x64 upgrade).
    fn mirror_limb_scaled(
        &mut self,
        right: [(u32, u32, u32, u32); 6],
        left: [(u32, u32, u32, u32); 6],
        s: u32,
    ) {
        let stride = self.width as usize;
        for (src, dst) in right.iter().zip(left.iter()) {
            let (sx, sy, sw, sh) = *src;
            let (dx, dy, _, _) = *dst;
            let pw = sw * s;
            let ph = sh * s;
            for row in 0..ph {
                for col in 0..pw {
                    let src_x = (sx * s + col) as usize;
                    let src_y = (sy * s + row) as usize;
                    let dst_x = (dx * s + pw - 1 - col) as usize;
                    let dst_y = (dy * s + row) as usize;
                    let px = self.pixels[src_y * stride + src_x];
                    self.pixels[dst_y * stride + dst_x] = px;
                }
            }
        }
    }

    /// Load one of the embedded official Minecraft default skins.
    pub fn from_preset(p: &SkinPreset) -> Self {
        let Some(file) = folamc_ui_kit::assets::EmbeddedAssets::get(p.asset) else {
            return Self::blank_64();
        };
        match Self::decode(&file.data) {
            Some(mut tex) => {
                tex.slim = p.slim;
                tex
            }
            None => Self::blank_64(),
        }
    }

    /// Detect the slim (Alex) model from the atlas alone — saved PNGs
    /// carry no variant flag. A classic arm paints its full 4px strip
    /// (back face x 52..56, rows 20..32); the slim back face is 3px, so
    /// the last column of that strip stays empty on slim skins.
    pub fn is_slim_texture(&self) -> bool {
        let s = self.scale as u32;
        let empty_at = |x: u32, y: u32| {
            let tx = ((x * s) as usize).min(self.width as usize - 1);
            let ty = ((y * s) as usize).min(self.height as usize - 1);
            self.pixels[ty * self.width as usize + tx][3] < 8
        };
        empty_at(54, 20) && empty_at(55, 20) && empty_at(55, 26)
    }
}

// ─── Player model ───────────────────────────────────────────────────────────

/// Where a face's texture rectangle sits on the 64x64 skin.
#[derive(Clone, Copy)]
struct FaceUv {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(Clone, Copy)]
struct BoxDef {
    /// Corner (min) in player units, Y up, player faces +Z.
    origin: [f32; 3],
    size: [f32; 3],
    inflate: f32,
    /// Face rect order: right (x-), left (x+), top (y+), bottom (y-),
    /// front (z+), back (z-).
    uv: [FaceUv; 6],
}

const fn uv(x: u32, y: u32, w: u32, h: u32) -> FaceUv {
    FaceUv { x, y, w, h }
}

/// The 1.8+ 64x64 player boxes: base layers then overlay layers.
const PLAYER_BOXES: [BoxDef; 12] = [
    // Head
    BoxDef {
        origin: [-4.0, 24.0, -4.0],
        size: [8.0, 8.0, 8.0],
        inflate: 0.0,
        uv: [
            uv(0, 8, 8, 8),
            uv(16, 8, 8, 8),
            uv(8, 0, 8, 8),
            uv(16, 0, 8, 8),
            uv(8, 8, 8, 8),
            uv(24, 8, 8, 8),
        ],
    },
    // Hat overlay
    BoxDef {
        origin: [-4.0, 24.0, -4.0],
        size: [8.0, 8.0, 8.0],
        inflate: 0.5,
        uv: [
            uv(32, 8, 8, 8),
            uv(48, 8, 8, 8),
            uv(40, 0, 8, 8),
            uv(48, 0, 8, 8),
            uv(40, 8, 8, 8),
            uv(56, 8, 8, 8),
        ],
    },
    // Body
    BoxDef {
        origin: [-4.0, 12.0, -2.0],
        size: [8.0, 12.0, 4.0],
        inflate: 0.0,
        uv: [
            uv(16, 20, 4, 12),
            uv(24, 20, 4, 12),
            uv(20, 16, 8, 4),
            uv(28, 16, 8, 4),
            uv(20, 20, 8, 12),
            uv(32, 20, 8, 12),
        ],
    },
    // Jacket overlay
    BoxDef {
        origin: [-4.0, 12.0, -2.0],
        size: [8.0, 12.0, 4.0],
        inflate: 0.25,
        uv: [
            uv(16, 36, 4, 12),
            uv(24, 36, 4, 12),
            uv(20, 32, 8, 4),
            uv(28, 32, 8, 4),
            uv(20, 36, 8, 12),
            uv(32, 36, 8, 12),
        ],
    },
    // Right arm
    BoxDef {
        origin: [-8.0, 12.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.0,
        uv: [
            uv(40, 20, 4, 12),
            uv(48, 20, 4, 12),
            uv(44, 16, 4, 4),
            uv(48, 16, 4, 4),
            uv(44, 20, 4, 12),
            uv(52, 20, 4, 12),
        ],
    },
    // Right sleeve overlay
    BoxDef {
        origin: [-8.0, 12.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.25,
        uv: [
            uv(40, 36, 4, 12),
            uv(48, 36, 4, 12),
            uv(44, 32, 4, 4),
            uv(48, 32, 4, 4),
            uv(44, 36, 4, 12),
            uv(52, 36, 4, 12),
        ],
    },
    // Left arm
    BoxDef {
        origin: [4.0, 12.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.0,
        uv: [
            uv(32, 52, 4, 12),
            uv(40, 52, 4, 12),
            uv(36, 48, 4, 4),
            uv(40, 48, 4, 4),
            uv(36, 52, 4, 12),
            uv(44, 52, 4, 12),
        ],
    },
    // Left sleeve overlay
    BoxDef {
        origin: [4.0, 12.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.25,
        uv: [
            uv(48, 52, 4, 12),
            uv(56, 52, 4, 12),
            uv(52, 48, 4, 4),
            uv(56, 48, 4, 4),
            uv(52, 52, 4, 12),
            uv(60, 52, 4, 12),
        ],
    },
    // Right leg
    BoxDef {
        origin: [-4.0, 0.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.0,
        uv: [
            uv(0, 20, 4, 12),
            uv(8, 20, 4, 12),
            uv(4, 16, 4, 4),
            uv(8, 16, 4, 4),
            uv(4, 20, 4, 12),
            uv(12, 20, 4, 12),
        ],
    },
    // Right pants overlay
    BoxDef {
        origin: [-4.0, 0.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.25,
        uv: [
            uv(0, 36, 4, 12),
            uv(8, 36, 4, 12),
            uv(4, 32, 4, 4),
            uv(8, 32, 4, 4),
            uv(4, 36, 4, 12),
            uv(12, 36, 4, 12),
        ],
    },
    // Left leg
    BoxDef {
        origin: [0.0, 0.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.0,
        uv: [
            uv(16, 52, 4, 12),
            uv(24, 52, 4, 12),
            uv(20, 48, 4, 4),
            uv(24, 48, 4, 4),
            uv(20, 52, 4, 12),
            uv(28, 52, 4, 12),
        ],
    },
    // Left pants overlay
    BoxDef {
        origin: [0.0, 0.0, -2.0],
        size: [4.0, 12.0, 4.0],
        inflate: 0.25,
        uv: [
            uv(0, 52, 4, 12),
            uv(8, 52, 4, 12),
            uv(4, 48, 4, 4),
            uv(8, 48, 4, 4),
            uv(4, 52, 4, 12),
            uv(12, 52, 4, 12),
        ],
    },
];

/// The same player boxes with slim (3px) arms when the skin uses the slim
/// model. Only the four arm boxes (base + sleeve overlay, right + left)
/// differ; the texture layout keeps 4px-deep side faces.
fn player_boxes(slim: bool) -> [BoxDef; 12] {
    let mut boxes = PLAYER_BOXES;
    if slim {
        // Right arm (attached at x = -4, extends to -7).
        boxes[4] = BoxDef {
            origin: [-7.0, 12.0, -2.0],
            size: [3.0, 12.0, 4.0],
            inflate: 0.0,
            uv: [
                uv(40, 20, 4, 12),
                uv(47, 20, 4, 12),
                uv(44, 16, 3, 4),
                uv(47, 16, 3, 4),
                uv(44, 20, 3, 12),
                uv(51, 20, 3, 12),
            ],
        };
        boxes[5] = BoxDef {
            origin: [-7.0, 12.0, -2.0],
            size: [3.0, 12.0, 4.0],
            inflate: 0.25,
            uv: [
                uv(40, 36, 4, 12),
                uv(47, 36, 4, 12),
                uv(44, 32, 3, 4),
                uv(47, 32, 3, 4),
                uv(44, 36, 3, 12),
                uv(51, 36, 3, 12),
            ],
        };
        // Left arm (attached at x = 4, extends to 7).
        boxes[6] = BoxDef {
            origin: [4.0, 12.0, -2.0],
            size: [3.0, 12.0, 4.0],
            inflate: 0.0,
            uv: [
                uv(32, 52, 4, 12),
                uv(39, 52, 4, 12),
                uv(36, 48, 3, 4),
                uv(39, 48, 3, 4),
                uv(36, 52, 3, 12),
                uv(43, 52, 3, 12),
            ],
        };
        boxes[7] = BoxDef {
            origin: [4.0, 12.0, -2.0],
            size: [3.0, 12.0, 4.0],
            inflate: 0.25,
            uv: [
                uv(48, 52, 4, 12),
                uv(55, 52, 4, 12),
                uv(52, 48, 3, 4),
                uv(55, 48, 3, 4),
                uv(52, 52, 3, 12),
                uv(59, 52, 3, 12),
            ],
        };
    }
    boxes
}

// ─── Renderer ───────────────────────────────────────────────────────────────

/// How far the virtual camera sits from the model, in player units.
const CAMERA_DISTANCE: f32 = 90.0;
/// Nearness gap below which two faces count as coplanar, so rounding does
/// not speckle them; the overlay layer sits ~3e-5 above its base.
const COPLANAR_NEARNESS: f32 = 1e-7;
/// Portrait output size (pixels). The model is 32 units tall.
pub(super) const RENDER_W: u32 = 150;
pub(super) const RENDER_H: u32 = 300;

#[derive(Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn normalized(self) -> Self {
        let len = (self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        Self {
            x: self.x / len,
            y: self.y / len,
            z: self.z / len,
        }
    }
}

/// Light comes from upper-front-left of the camera.
const LIGHT: Vec3 = Vec3 {
    x: -0.36,
    y: 0.78,
    z: 0.51,
};

/// One face: its four projected corners, texture coordinates, depth and shade.
struct ScreenFace {
    pts: [(f32, f32, f32); 4],
    uvs: [(f32, f32); 4],
    /// Source texture rectangle in 64x64 skin pixels.
    rect: (u32, u32, u32, u32),
    depth: f32,
    shade: f32,
}

/// One box's animation swing: a rotation around the X axis through a
/// joint `pivot` (world/player units, Y up) — the walk cycle's arms and
/// legs pivot at their shoulders/hips.
#[derive(Clone, Copy)]
struct BoxSwing {
    pivot: [f32; 3],
    angle_deg: f32,
}

/// The walk cycle at phase `t` (radians): limbs alternate — right arm and
/// left leg swing together against the left arm and right leg. The head
/// and torso stay level, and the model sinks as the legs spread so the
/// feet stay on the ground.
/// The per-box swings come back in PLAYER_BOXES order (base + overlay of
/// head, torso, right arm, left arm, right leg, left leg).
fn walk_pose(t: f32, slim: bool) -> ([BoxSwing; 12], f32) {
    let s = t.sin();
    let arm_deg = 25.0;
    let leg_deg = 32.0;
    let leg_length = 12.0;
    // Arm pivots sit at the shoulder joints — the arm's own centre line
    // (classic 4px-wide arms center at ±6, slim 3px at ±5.5).
    let arm_x = if slim { 5.5 } else { 6.0 };
    let still = BoxSwing {
        pivot: [0.0, 12.0, 0.0],
        angle_deg: 0.0,
    };
    let right_arm = BoxSwing {
        pivot: [-arm_x, 22.0, 0.0],
        angle_deg: s * arm_deg,
    };
    let left_arm = BoxSwing {
        pivot: [arm_x, 22.0, 0.0],
        angle_deg: -s * arm_deg,
    };
    let right_leg = BoxSwing {
        pivot: [-2.0, 12.0, 0.0],
        angle_deg: -s * leg_deg,
    };
    let left_leg = BoxSwing {
        pivot: [2.0, 12.0, 0.0],
        angle_deg: s * leg_deg,
    };
    let bob = leg_length * ((s * leg_deg).to_radians().cos() - 1.0);
    (
        [
            still, still, // head + hat stay level
            still, still, // torso + jacket stay put
            right_arm, right_arm, // right arm + sleeve
            left_arm, left_arm, // left arm + sleeve
            right_leg, right_leg, // right leg + pants
            left_leg, left_leg, // left leg + pants
        ],
        bob,
    )
}

/// Rotate one point around a joint pivot on the X axis and add the
/// whole-model bob (positive = up).
fn apply_swing(p: [f32; 3], pivot: [f32; 3], angle_deg: f32, bob: f32) -> [f32; 3] {
    if angle_deg == 0.0 && bob == 0.0 {
        return p;
    }
    let a = angle_deg.to_radians();
    let (sa, ca) = a.sin_cos();
    let dy = p[1] - pivot[1];
    let dz = p[2] - pivot[2];
    [
        p[0],
        pivot[1] + dy * ca - dz * sa + bob,
        pivot[2] + dy * sa + dz * ca,
    ]
}

/// Render the player model with `skin` applied at the given view angles.
///
/// * `yaw_deg` — turntable rotation around the model's Y axis.
/// * `pitch_deg` — vertical tilt (positive looks down at the player).
/// * `zoom` — 1.0 fits the full model with margin.
pub(super) fn render_player(
    skin: &SkinTexture,
    yaw_deg: f32,
    pitch_deg: f32,
    zoom: f32,
) -> Arc<RenderImage> {
    render_player_sized(skin, yaw_deg, pitch_deg, zoom, RENDER_W, RENDER_H)
}

/// The big Skins-tab preview, walking: the full player model animated at
/// walk-cycle phase `walk_t` (radians) on top of the usual view angles —
/// arms and legs swing on their joints, the model bobs.
pub(super) fn render_player_posed(
    skin: &SkinTexture,
    yaw_deg: f32,
    pitch_deg: f32,
    zoom: f32,
    walk_t: f32,
) -> Arc<RenderImage> {
    let boxes = player_boxes(skin.slim);
    let (swings, bob) = walk_pose(walk_t, skin.slim);
    let unit_px = zoom * (RENDER_H as f32) / 40.0;
    render_boxes_posed(
        skin,
        &boxes,
        yaw_deg,
        pitch_deg,
        unit_px,
        16.0,
        RENDER_W,
        RENDER_H,
        Some((&swings, bob)),
    )
}

/// Same renderer at an arbitrary output size — used for the small 3D
/// avatars on the default-skins cards (the big preview keeps RENDER_W x
/// RENDER_H).
pub(super) fn render_player_sized(
    skin: &SkinTexture,
    yaw_deg: f32,
    pitch_deg: f32,
    zoom: f32,
    out_w: u32,
    out_h: u32,
) -> Arc<RenderImage> {
    let boxes = player_boxes(skin.slim);
    let unit_px = zoom * (out_h as f32) / 40.0;
    render_boxes(
        skin, &boxes, yaw_deg, pitch_deg, unit_px, 16.0, out_w, out_h,
    )
}

/// Head-and-hat-only render, used for the saved-skin card thumbnails so
/// they show the player's face instead of a crop of the raw texture sheet.
pub(super) fn render_head(
    skin: &SkinTexture,
    yaw_deg: f32,
    pitch_deg: f32,
    out_w: u32,
    out_h: u32,
) -> Arc<RenderImage> {
    let boxes = player_boxes(skin.slim);
    let unit_px = (out_h as f32) / 12.0;
    render_boxes(
        skin,
        &boxes[..2],
        yaw_deg,
        pitch_deg,
        unit_px,
        28.0,
        out_w,
        out_h,
    )
}

fn render_boxes(
    skin: &SkinTexture,
    boxes: &[BoxDef],
    yaw_deg: f32,
    pitch_deg: f32,
    unit_px: f32,
    center_y: f32,
    out_w: u32,
    out_h: u32,
) -> Arc<RenderImage> {
    render_boxes_posed(
        skin,
        boxes,
        yaw_deg,
        pitch_deg,
        unit_px,
        center_y,
        out_w,
        out_h,
        None,
    )
}

/// The renderer proper. `pose` carries the per-box joint swings and the
/// whole-model bob of an animation frame (`None` renders the model still —
/// the card thumbnails and the head renders pass that).
fn render_boxes_posed(
    skin: &SkinTexture,
    boxes: &[BoxDef],
    yaw_deg: f32,
    pitch_deg: f32,
    unit_px: f32,
    center_y: f32,
    out_w: u32,
    out_h: u32,
    pose: Option<(&[BoxSwing], f32)>,
) -> Arc<RenderImage> {
    let buffer = raster_boxes_posed(
        skin,
        boxes,
        yaw_deg,
        pitch_deg,
        unit_px,
        center_y,
        out_w,
        out_h,
        pose,
    );
    let img = image::ImageBuffer::from_fn(out_w, out_h, |x, y| {
        image::Rgba(buffer[(y * out_w + x) as usize])
    });
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

/// The head alone, rasterized — what [`render_head`] wraps for the window.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn raster_head(skin: &SkinTexture, yaw_deg: f32, pitch_deg: f32, out_w: u32, out_h: u32) -> Vec<[u8; 4]> {
    let boxes = player_boxes(skin.slim);
    let unit_px = (out_h as f32) / 12.0;
    raster_boxes_posed(
        skin,
        &boxes[..2],
        yaw_deg,
        pitch_deg,
        unit_px,
        28.0,
        out_w,
        out_h,
        None,
    )
}

/// The raster on its own: the posed boxes as a `out_w * out_h` buffer of
/// BGRA texels (the byte order GPUI paints), row by row. Pure, so the way
/// the texture falls onto each face is tested without a window.
#[allow(clippy::too_many_arguments)]
fn raster_boxes_posed(
    skin: &SkinTexture,
    boxes: &[BoxDef],
    yaw_deg: f32,
    pitch_deg: f32,
    unit_px: f32,
    center_y: f32,
    out_w: u32,
    out_h: u32,
    pose: Option<(&[BoxSwing], f32)>,
) -> Vec<[u8; 4]> {
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.to_radians();
    let (syaw, cyaw) = yaw.sin_cos();
    let (spitch, cpitch) = pitch.sin_cos();

    // Camera-space transform of a world point (model centred on
    // `center_y`). The camera sits at +Z looking toward the model.
    let to_camera = |p: [f32; 3]| -> [f32; 3] {
        let (x, y, z) = (p[0], p[1] - center_y, p[2]);
        let x1 = x * cyaw + z * syaw;
        let z1 = -x * syaw + z * cyaw;
        let y2 = y * cpitch - z1 * spitch;
        let z2 = y * spitch + z1 * cpitch;
        [x1, y2, z2]
    };
    // The same rotation applied to a direction vector.
    let rotate_dir = |d: [f32; 3]| -> [f32; 3] {
        let (x, y, z) = (d[0], d[1], d[2]);
        let x1 = x * cyaw + z * syaw;
        let z1 = -x * syaw + z * cyaw;
        let y2 = y * cpitch - z1 * spitch;
        let z2 = y * spitch + z1 * cpitch;
        [x1, y2, z2]
    };

    let focal = unit_px * CAMERA_DISTANCE;
    let cx = out_w as f32 * 0.5;
    let cy = out_h as f32 * 0.5;
    let project = |p: [f32; 3]| -> (f32, f32, f32) {
        // Depth from the camera (at +Z): closer points divide by less.
        let denom = (CAMERA_DISTANCE - p[2]).max(1.0);
        (cx + focal * p[0] / denom, cy - focal * p[1] / denom, p[2])
    };

    // Box corners for one face as (corner index, u fraction, v fraction),
    // wound so the texture rect maps correctly onto each face.
    // Corner indexing: 0 (x0,y0,z0) 1 (x1,y0,z0) 2 (x1,y1,z0) 3 (x0,y1,z0)
    //                  4 (x0,y0,z1) 5 (x1,y0,z1) 6 (x1,y1,z1) 7 (x0,y1,z1)
    const FACES: [[(usize, f32, f32); 4]; 6] = [
        // right (x-): u runs from the back edge to the front edge; v is 0
        // at the top of the part and 1 at the bottom (textures are stored
        // top-down, so the old mapping rendered every side face upside down).
        [(0, 0.0, 1.0), (4, 1.0, 1.0), (7, 1.0, 0.0), (3, 0.0, 0.0)],
        // left (x+): u runs from the front edge to the back edge
        [(5, 0.0, 1.0), (1, 1.0, 1.0), (2, 1.0, 0.0), (6, 0.0, 0.0)],
        // top (y+): u along +x, v along +z
        [(3, 0.0, 0.0), (2, 1.0, 0.0), (6, 1.0, 1.0), (7, 0.0, 1.0)],
        // bottom (y-): u along +x; the rect's top row (v = 0) is the BACK
        // edge and its bottom row the front one, the way Minecraft lays the
        // underside out (a head's underside shows hair at the back of the
        // rect and the chin at the front).
        [(4, 0.0, 1.0), (5, 1.0, 1.0), (1, 1.0, 0.0), (0, 0.0, 0.0)],
        // front (z+): u along +x, v down
        [(4, 0.0, 1.0), (5, 1.0, 1.0), (6, 1.0, 0.0), (7, 0.0, 0.0)],
        // back (z-): u along -x, v down
        [(1, 0.0, 1.0), (0, 1.0, 1.0), (3, 1.0, 0.0), (2, 0.0, 0.0)],
    ];
    // World-space outward normals matching the face order above.
    const NORMALS: [[f32; 3]; 6] = [
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];

    let mut faces: Vec<ScreenFace> = Vec::with_capacity(boxes.len() * 6);

    for (bi, b) in boxes.iter().enumerate() {
        // The animation frame's swing for this box (indexed in
        // PLAYER_BOXES order — the head-only render slices keep indices 0/1
        // aligned), plus the model-wide bob.
        let (swing, bob) = match pose {
            Some((swings, bob)) => (swings.get(bi).copied(), bob),
            None => (None, 0.0),
        };
        let (pivot, angle_deg) = match swing {
            Some(s) => (s.pivot, s.angle_deg),
            None => ([0.0, 12.0, 0.0], 0.0),
        };
        let posed = |p: [f32; 3]| apply_swing(p, pivot, angle_deg, bob);
        let inf = b.inflate;
        let (x0, y0, z0) = (b.origin[0] - inf, b.origin[1] - inf, b.origin[2] - inf);
        let (x1, y1, z1) = (
            b.origin[0] + b.size[0] + inf,
            b.origin[1] + b.size[1] + inf,
            b.origin[2] + b.size[2] + inf,
        );
        let c = [
            to_camera(posed([x0, y0, z0])),
            to_camera(posed([x1, y0, z0])),
            to_camera(posed([x1, y1, z0])),
            to_camera(posed([x0, y1, z0])),
            to_camera(posed([x0, y0, z1])),
            to_camera(posed([x1, y0, z1])),
            to_camera(posed([x1, y1, z1])),
            to_camera(posed([x0, y1, z1])),
        ];

        for (fi, face) in FACES.iter().enumerate() {
            let fuv = &b.uv[fi];
            // The normal swings with its limb.
            let [x, y, z] = rotate_dir(apply_swing(NORMALS[fi], [0.0; 3], angle_deg, 0.0));
            let n = Vec3 { x, y, z }.normalized();
            // Opposite corners average to the face centre.
            let (near, far) = (c[face[0].0], c[face[2].0]);
            let center = [
                (near[0] + far[0]) / 2.0,
                (near[1] + far[1]) / 2.0,
                (near[2] + far[2]) / 2.0,
            ];
            // Vector from the face centre toward the camera (at +Z).
            let to_camera_dir = Vec3 {
                x: -center[0],
                y: -center[1],
                z: CAMERA_DISTANCE - center[2],
            }
            .normalized();
            if n.dot(to_camera_dir) <= 0.0 {
                continue; // backface
            }
            let shade = 0.45 + 0.55 * n.dot(LIGHT).max(0.0);

            let mut pts = [(0.0f32, 0.0f32, 0.0f32); 4];
            let mut depth = 0.0f32;
            let mut uvs = [(0.0f32, 0.0f32); 4];
            for i in 0..4 {
                let (ci, uf, vf) = face[i];
                let sp = project(c[ci]);
                pts[i] = sp;
                depth += sp.2;
                uvs[i] = (
                    fuv.x as f32 + uf * fuv.w as f32,
                    fuv.y as f32 + vf * fuv.h as f32,
                );
            }
            faces.push(ScreenFace {
                pts,
                uvs,
                rect: (fuv.x, fuv.y, fuv.w, fuv.h),
                depth: depth / 4.0,
                shade,
            });
        }
    }

    // Painter's algorithm: far faces first (the camera is at +Z, so a
    // larger depth is nearer).
    faces.sort_by(|a, b| {
        a.depth
            .partial_cmp(&b.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut buffer: Vec<[u8; 4]> = vec![[0, 0, 0, 0]; (out_w * out_h) as usize];
    // Swinging limbs cross the torso and each other, which whole-face
    // sorting cannot order — nearness is settled per pixel.
    let mut nearness = vec![0.0f32; buffer.len()];
    for f in &faces {
        // Two triangles: (0,1,2) and (0,2,3).
        let buf_size = (out_w, out_h);
        raster_triangle(&mut buffer, &mut nearness, buf_size, f, 0, 1, 2, skin);
        raster_triangle(&mut buffer, &mut nearness, buf_size, f, 0, 2, 3, skin);
    }

    buffer
}

/// Fill one textured triangle of a face (barycentric interpolation),
/// keeping the nearest texel per pixel. `nearness` holds 1 / distance to
/// the camera, which interpolates linearly on screen.
fn raster_triangle(
    buffer: &mut [[u8; 4]],
    nearness: &mut [f32],
    buf_size: (u32, u32),
    f: &ScreenFace,
    a: usize,
    b: usize,
    c: usize,
    skin: &SkinTexture,
) {
    let (buf_w, buf_h) = buf_size;
    let (ax, ay) = (f.pts[a].0, f.pts[a].1);
    let (bx, by) = (f.pts[b].0, f.pts[b].1);
    let (cx, cy) = (f.pts[c].0, f.pts[c].1);
    let min_x = ax.min(bx).min(cx).floor().max(0.0) as i32;
    let max_x = ax.max(bx).max(cx).ceil().min(buf_w as f32 - 1.0) as i32;
    let min_y = ay.min(by).min(cy).floor().max(0.0) as i32;
    let max_y = ay.max(by).max(cy).ceil().min(buf_h as f32 - 1.0) as i32;
    let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    if area.abs() < 1e-6 {
        return;
    }
    let near = |corner: usize| 1.0 / (CAMERA_DISTANCE - f.pts[corner].2).max(1.0);
    let (near_a, near_b, near_c) = (near(a), near(b), near(c));
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let w0 = ((bx - x) * (cy - y) - (by - y) * (cx - x)) / area;
            let w1 = ((cx - x) * (ay - y) - (cy - y) * (ax - x)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let pixel = (py as u32 * buf_w + px as u32) as usize;
            let pixel_nearness = w0 * near_a + w1 * near_b + w2 * near_c;
            if pixel_nearness < nearness[pixel] - COPLANAR_NEARNESS {
                continue;
            }
            let u = w0 * f.uvs[a].0 + w1 * f.uvs[b].0 + w2 * f.uvs[c].0;
            let v = w0 * f.uvs[a].1 + w1 * f.uvs[b].1 + w2 * f.uvs[c].1;
            let texel = skin.sample_rect(u, v, f.rect);
            if texel[3] < 8 {
                continue;
            }
            let shade = f.shade;
            // GPUI's RenderImage stores processed pixels as BGRA (the asset
            // decoder swaps R/B too). Writing RGBA here made every skin
            // preview display with red and blue swapped.
            let out = [
                (texel[2] as f32 * shade) as u8,
                (texel[1] as f32 * shade) as u8,
                (texel[0] as f32 * shade) as u8,
                texel[3],
            ];
            buffer[pixel] = out;
            nearness[pixel] = pixel_nearness;
        }
    }
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` here — it would import gpui-kit's custom
    // `test` attribute macro, which then shadows the built-in #[test].
    use super::{
        apply_swing, raster_head, render_head, render_player, render_player_posed, walk_pose,
        SkinTexture, RENDER_H, RENDER_W,
    };
    use crate::javaclient::skins::{SkinState, SKIN_PRESETS, WALK_STRIDE_MS};

    /// Evenly spaced phases of one stride.
    fn stride_phases(count: usize) -> impl Iterator<Item = f32> {
        (0..count).map(move |i| i as f32 * std::f32::consts::TAU / count as f32)
    }

    /// A pure-colour texel (red, green or blue) as the buffer holds it:
    /// opaque, one channel lit, the other two dark. `channel` is the
    /// buffer's index of the lit channel (the buffer is BGRA: red is 2,
    /// green 1, blue 0).
    fn lit(texel: [u8; 4], channel: usize) -> bool {
        texel[3] > 200
            && texel[channel] > 60
            && (0..3).all(|other| other == channel || texel[other] < 24)
    }

    /// The buffer positions of the texels of one pure colour.
    fn positions(buffer: &[[u8; 4]], width: u32, channel: usize) -> Vec<(usize, usize)> {
        buffer
            .iter()
            .enumerate()
            .filter(|(_, texel)| lit(**texel, channel))
            .map(|(index, _)| (index % width as usize, index / width as usize))
            .collect()
    }

    /// The average distance from each of `from` to its nearest of `to`.
    fn average_distance(from: &[(usize, usize)], to: &[(usize, usize)]) -> usize {
        from.iter()
            .map(|p| {
                to.iter()
                    .map(|q| p.0.abs_diff(q.0) + p.1.abs_diff(q.1))
                    .min()
                    .unwrap_or(usize::MAX)
            })
            .sum::<usize>()
            / from.len().max(1)
    }

    /// The underside of a box shows its texture the right way round: the
    /// bottom row of the texture rect is the edge that meets the front
    /// face. (It used to be the top row, so a head's underside showed the
    /// hair under the chin and the skin at the back.)
    #[test]
    fn the_undersides_front_edge_meets_the_front_face() {
        let mut t = SkinTexture::blank_64();
        // The head's front face: green.
        for y in 8..16u32 {
            for x in 8..16u32 {
                t.put(x, y, [0, 255, 0, 255]);
            }
        }
        // The head's underside, (16,0)-(24,8): its top half red (the back
        // edge), its bottom half blue (the front edge).
        for x in 16..24u32 {
            for y in 0..4u32 {
                t.put(x, y, [255, 0, 0, 255]);
            }
            for y in 4..8u32 {
                t.put(x, y, [0, 0, 255, 255]);
            }
        }
        // Seen from the front and a little below: the front face and the
        // underside are both on screen.
        let buffer = raster_head(&t, 0.0, -30.0, 96, 96);
        let green = positions(&buffer, 96, 1);
        let red = positions(&buffer, 96, 2);
        let blue = positions(&buffer, 96, 0);
        assert!(!green.is_empty() && !red.is_empty() && !blue.is_empty());
        let blue_to_front = average_distance(&blue, &green);
        let red_to_front = average_distance(&red, &green);
        assert!(
            blue_to_front < red_to_front,
            "the blue half is the front edge and must meet the front face: blue {blue_to_front}px away, red {red_to_front}px"
        );
    }

    /// Every texel of a face is as wide as the others: the first and the
    /// last used to come out half width (the texture sat half a pixel
    /// toward the face's top-left).
    #[test]
    fn every_texel_of_a_face_is_the_same_width() {
        let mut t = SkinTexture::blank_64();
        // The head's front face: seven red columns and one blue column.
        for y in 8..16u32 {
            for x in 8..15u32 {
                t.put(x, y, [255, 0, 0, 255]);
            }
            t.put(15, y, [0, 0, 255, 255]);
        }
        // Straight on, the face fills its width evenly.
        let buffer = raster_head(&t, 0.0, 0.0, 160, 160);
        let red = positions(&buffer, 160, 2).len();
        let blue = positions(&buffer, 160, 0).len();
        let share = blue as f32 / (red + blue) as f32;
        assert!(
            (0.115..=0.135).contains(&share),
            "one column of eight is an eighth of the face: {share}"
        );
    }

    #[test]
    fn renders_a_visible_shaded_player() {
        let preset = SKIN_PRESETS[0];
        let tex = SkinTexture::from_preset(&preset);
        let frame = render_player(&tex, 18.0, 6.0, 1.0);
        let size = frame.size(0);
        assert_eq!(
            (size.width.0 as u32, size.height.0 as u32),
            (RENDER_W, RENDER_H)
        );
        let bytes = frame.as_bytes(0).expect("frame data");
        let opaque = bytes.chunks(4).filter(|c| c[3] > 200).count();
        let total = (RENDER_W * RENDER_H) as usize;
        // The player should cover a meaningful share of the portrait canvas
        // (the model is ~1/4 of the width and ~2/3 of the height).
        let ratio = opaque as f32 / total as f32;
        assert!(ratio > 0.25 && ratio < 0.9, "unexpected coverage {ratio}");
        // Face shading: not every opaque pixel is the base color (shadows).
        let colors: std::collections::HashSet<u8> = bytes
            .chunks(4)
            .filter(|c| c[3] > 200)
            .map(|c| c[0])
            .collect();
        assert!(colors.len() > 4, "expected shaded variants, got {colors:?}");
    }

    #[test]
    fn legacy_32h_skins_upgrade_to_64() {
        let mut t = SkinTexture::blank_64();
        // Paint the right-leg front face rect, then mirror it.
        for y in 0..12u32 {
            for x in 0..4u32 {
                t.put(4 + x, 20 + y, [200, 10, 10, 255]);
            }
        }
        let right = [
            (4u32, 16u32, 4u32, 4u32),
            (8, 16, 4, 4),
            (0, 20, 4, 12),
            (4, 20, 4, 12),
            (8, 20, 4, 12),
            (12, 20, 4, 12),
        ];
        let left = [
            (20u32, 48u32, 4u32, 4u32),
            (24, 48, 4, 4),
            (24, 52, 4, 12),
            (20, 52, 4, 12),
            (16, 52, 4, 12),
            (28, 52, 4, 12),
        ];
        t.mirror_limb_scaled(right, left, 1);
        // Left-leg front face now holds the mirrored color.
        assert_eq!(t.pixels[(52 * 64 + 20) as usize], [200, 10, 10, 255]);
    }

    #[test]
    fn all_official_default_skins_decode_and_render() {
        for preset in SKIN_PRESETS.iter() {
            let tex = SkinTexture::from_preset(preset);
            assert_eq!(
                (tex.width, tex.height),
                (64, 64),
                "{}: embedded texture missing or wrong size",
                preset.name
            );
            // A real player skin paints the whole base layer (~1632 texels).
            let opaque_texels = tex.pixels.iter().filter(|p| p[3] > 200).count();
            assert!(
                opaque_texels > 1500,
                "{}: only {opaque_texels} opaque texture pixels",
                preset.name
            );
            let frame = render_player(&tex, 18.0, 6.0, 1.0);
            let bytes = frame.as_bytes(0).expect("frame data");
            let opaque = bytes.chunks(4).filter(|c| c[3] > 200).count();
            let ratio = opaque as f32 / (RENDER_W * RENDER_H) as f32;
            assert!(
                ratio > 0.2 && ratio < 0.9,
                "{}: unexpected coverage {ratio}",
                preset.name
            );
        }
    }

    #[test]
    fn walk_pose_visibly_moves_the_model() {
        let preset = SKIN_PRESETS[0];
        let tex = SkinTexture::from_preset(&preset);
        let still = render_player(&tex, 18.0, 6.0, 1.0);
        let posed = render_player_posed(&tex, 18.0, 6.0, 1.0, std::f32::consts::FRAC_PI_2);
        let a = still.as_bytes(0).expect("still frame data");
        let b = posed.as_bytes(0).expect("posed frame data");
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
        assert!(
            differing > 200,
            "the walk pose must visibly move the model: {differing}"
        );
        // The posed render still covers a comparable share of the canvas —
        // limbs swing out, nothing flies off-frame.
        let opaque = b.chunks(4).filter(|c| c[3] > 200).count();
        let ratio = opaque as f32 / (RENDER_W * RENDER_H) as f32;
        assert!(ratio > 0.2 && ratio < 0.9, "unexpected coverage {ratio}");
    }

    #[test]
    fn walk_speed_does_not_depend_on_the_frame_rate() {
        for fps in [30.0, 60.0, 144.0] {
            let mut state = SkinState::new(0.0);
            let frames = (WALK_STRIDE_MS / 4.0 * fps / 1000.0) as usize;
            for frame in 0..=frames {
                let now_ms = frame as f64 * WALK_STRIDE_MS / 4.0 / frames as f64;
                // The view ticks the state twice per frame.
                state.is_animating(now_ms);
                state.is_animating(now_ms);
            }
            assert!(
                (state.walk_phase - std::f32::consts::FRAC_PI_2).abs() < 0.01,
                "a quarter stride at {fps} fps ended at phase {}",
                state.walk_phase
            );
        }
    }

    #[test]
    fn idle_spin_speed_does_not_depend_on_the_frame_rate() {
        for fps in [30, 60, 144] {
            let mut state = SkinState::new(0.0);
            state.is_animating(5000.0);
            let start = state.preview_yaw;
            for frame in 1..=fps {
                let now_ms = 5000.0 + frame as f64 * 1000.0 / fps as f64;
                state.is_animating(now_ms);
                state.is_animating(now_ms);
            }
            let turned = state.preview_yaw - start;
            assert!(
                (turned - 16.0).abs() < 0.1,
                "{fps} fps turned {turned} degrees"
            );
        }
    }

    #[test]
    fn walking_keeps_a_foot_on_the_ground() {
        for t in stride_phases(48) {
            let (swings, bob) = walk_pose(t, false);
            let sole_height = |leg: usize| {
                let s = swings[leg];
                apply_swing([s.pivot[0], 0.0, 0.0], s.pivot, s.angle_deg, bob)[1]
            };
            let lowest = sole_height(8).min(sole_height(10));
            assert!(lowest.abs() < 0.01, "phase {t}: lowest foot at {lowest}");
        }
    }

    #[test]
    fn a_forward_leg_shows_its_sole() {
        let mut tex = SkinTexture::blank_64();
        tex.pixels.fill([200, 0, 0, 255]);
        for (x0, y0) in [(8, 16), (24, 48), (8, 32), (8, 48)] {
            for y in y0..y0 + 4 {
                for x in x0..x0 + 4 {
                    tex.put(x, y, [0, 200, 0, 255]);
                }
            }
        }
        let most_sole_pixels = stride_phases(24)
            .map(|t| {
                let frame = render_player_posed(&tex, 0.0, 0.0, 1.0, t);
                let bytes = frame.as_bytes(0).expect("frame data");
                bytes.chunks(4).filter(|c| c[1] > 0).count()
            })
            .max()
            .unwrap();
        assert!(most_sole_pixels > 200, "sole pixels: {most_sole_pixels}");
    }

    #[test]
    fn head_thumbnail_renders() {
        let tex = SkinTexture::from_preset(&SKIN_PRESETS[1]); // Alex (slim)
        let frame = render_head(&tex, 22.0, 4.0, 72, 72);
        let size = frame.size(0);
        assert_eq!((size.width.0 as u32, size.height.0 as u32), (72, 72));
        let bytes = frame.as_bytes(0).expect("frame data");
        let opaque = bytes.chunks(4).filter(|c| c[3] > 200).count();
        assert!(opaque > 500, "head render too empty: {opaque}");
    }

    /// Visual check helper: writes rendered PNGs to the temp folder so the
    /// skins can be inspected by eye (`cargo test dump_default_skin_previews
    /// -- --ignored`).
    #[test]
    #[ignore]
    fn dump_default_skin_previews() {
        let dir = std::env::temp_dir().join("folamc-skin-previews");
        std::fs::create_dir_all(&dir).unwrap();
        for preset in SKIN_PRESETS.iter() {
            let tex = SkinTexture::from_preset(preset);
            let slug = preset.name.to_lowercase();
            let frame = render_player(&tex, 18.0, 6.0, 1.0);
            save_bgra_png(&frame, &dir.join(format!("{slug}.png")), RENDER_W, RENDER_H);
            let head = render_head(&tex, 22.0, 4.0, 144, 144);
            save_bgra_png(&head, &dir.join(format!("{slug}-head.png")), 144, 144);
        }
    }

    /// Visual check helper: one stride as a PNG sheet, a row per view angle
    /// (`cargo test dump_walk_sheet -- --ignored`).
    #[test]
    #[ignore]
    fn dump_walk_sheet() {
        const COLUMNS: u32 = 8;
        let views = [(18.0, 6.0), (90.0, 0.0), (-45.0, 20.0), (180.0, 6.0)];
        let tex = SkinTexture::from_preset(&SKIN_PRESETS[0]);
        let mut sheet = image::RgbaImage::new(RENDER_W * COLUMNS, RENDER_H * views.len() as u32);
        for (row, (yaw, pitch)) in views.into_iter().enumerate() {
            for (column, t) in stride_phases(COLUMNS as usize).enumerate() {
                let frame = render_player_posed(&tex, yaw, pitch, 1.0, t);
                let bytes = frame.as_bytes(0).expect("frame data");
                for (i, px) in bytes.chunks_exact(4).enumerate() {
                    let x = column as u32 * RENDER_W + i as u32 % RENDER_W;
                    let y = row as u32 * RENDER_H + i as u32 / RENDER_W;
                    sheet.put_pixel(x, y, image::Rgba([px[2], px[1], px[0], px[3]]));
                }
            }
        }
        sheet
            .save(std::env::temp_dir().join("folamc-skin-walk.png"))
            .unwrap();
    }

    fn save_bgra_png(
        frame: &std::sync::Arc<gpui_kit::RenderImage>,
        path: &std::path::Path,
        w: u32,
        h: u32,
    ) {
        let bytes = frame.as_bytes(0).expect("frame data");
        let mut rgba = Vec::with_capacity(bytes.len());
        for px in bytes.chunks_exact(4) {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        image::save_buffer(path, &rgba, w, h, image::ExtendedColorType::Rgba8).unwrap();
    }
}
