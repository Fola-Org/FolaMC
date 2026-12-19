package org.fola.folamc.ui;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.view.MotionEvent;
import android.view.View;

import java.util.ArrayList;
import java.util.List;

/**
 * The 3D player preview — a faithful port of the desktop's skin3d.rs
 * software renderer onto Android Canvas:
 *
 * - the same 12-box model (head/hat/body/jacket/arms+sleeves/legs+pants)
 *   with the slim-Alex arm variants;
 * - the same 64x64 UV layout, legacy 64x32 mirroring included;
 * - the same face winding + backface culling;
 * - the same shading: 0.45 + 0.55 * max(n.L, 0), L from upper-front-left;
 * - the same painter's order (faces sorted far to near);
 * - the same interactions: drag to rotate (yaw dx*0.6, pitch dy*0.4
 *   clamped -30..45), pinch to zoom (0.6..1.8), idle turntable after 4s.
 */
public final class SkinRenderer extends View {

    // ── the box model (all units are skin pixels) ─────────────────────

    private static final class Box {
        final float ox;
        final float oy;
        final float oz;
        final float sx;
        final float sy;
        final float sz;
        final float inflate;
        final int[][] uv; // 6 faces: {x, y, w, h} in right/left/top/bottom/front/back order

        Box(float ox, float oy, float oz, float sx, float sy, float sz,
            float inflate, int[][] uv) {
            this.ox = ox;
            this.oy = oy;
            this.oz = oz;
            this.sx = sx;
            this.sy = sy;
            this.sz = sz;
            this.inflate = inflate;
            this.uv = uv;
        }
    }

    private static Box[] playerBoxes(boolean slim) {
        List<Box> boxes = new ArrayList<Box>();
        boxes.add(new Box(-4, 24, -4, 8, 8, 8, 0f, new int[][]{
                {0, 8, 8, 8}, {16, 8, 8, 8}, {8, 0, 8, 8}, {16, 0, 8, 8},
                {8, 8, 8, 8}, {24, 8, 8, 8}}));
        boxes.add(new Box(-4, 24, -4, 8, 8, 8, 0.5f, new int[][]{
                {32, 8, 8, 8}, {48, 8, 8, 8}, {40, 0, 8, 8}, {48, 0, 8, 8},
                {40, 8, 8, 8}, {56, 8, 8, 8}}));
        boxes.add(new Box(-4, 12, -2, 8, 12, 4, 0f, new int[][]{
                {16, 20, 4, 12}, {24, 20, 4, 12}, {20, 16, 8, 4}, {28, 16, 8, 4},
                {20, 20, 8, 12}, {32, 20, 8, 12}}));
        boxes.add(new Box(-4, 12, -2, 8, 12, 4, 0.25f, new int[][]{
                {16, 36, 4, 12}, {24, 36, 4, 12}, {20, 32, 8, 4}, {28, 32, 8, 4},
                {20, 36, 8, 12}, {32, 36, 8, 12}}));
        if (slim) {
            boxes.add(new Box(-7, 12, -2, 3, 12, 4, 0f, new int[][]{
                    {40, 20, 4, 12}, {47, 20, 4, 12}, {44, 16, 3, 4}, {47, 16, 3, 4},
                    {44, 20, 3, 12}, {51, 20, 3, 12}}));
            boxes.add(new Box(-7, 12, -2, 3, 12, 4, 0.25f, new int[][]{
                    {40, 36, 4, 12}, {47, 36, 4, 12}, {44, 32, 3, 4}, {47, 32, 3, 4},
                    {44, 36, 3, 12}, {51, 36, 3, 12}}));
            boxes.add(new Box(4, 12, -2, 3, 12, 4, 0f, new int[][]{
                    {32, 52, 4, 12}, {39, 52, 4, 12}, {36, 48, 3, 4}, {39, 48, 3, 4},
                    {36, 52, 3, 12}, {43, 52, 3, 12}}));
            boxes.add(new Box(4, 12, -2, 3, 12, 4, 0.25f, new int[][]{
                    {48, 52, 4, 12}, {55, 52, 4, 12}, {52, 48, 3, 4}, {55, 48, 3, 4},
                    {52, 52, 3, 12}, {59, 52, 3, 12}}));
        } else {
            boxes.add(new Box(-8, 12, -2, 4, 12, 4, 0f, new int[][]{
                    {40, 20, 4, 12}, {48, 20, 4, 12}, {44, 16, 4, 4}, {48, 16, 4, 4},
                    {44, 20, 4, 12}, {52, 20, 4, 12}}));
            boxes.add(new Box(-8, 12, -2, 4, 12, 4, 0.25f, new int[][]{
                    {40, 36, 4, 12}, {48, 36, 4, 12}, {44, 32, 4, 4}, {48, 32, 4, 4},
                    {44, 36, 4, 12}, {52, 36, 4, 12}}));
            boxes.add(new Box(4, 12, -2, 4, 12, 4, 0f, new int[][]{
                    {32, 52, 4, 12}, {40, 52, 4, 12}, {36, 48, 4, 4}, {40, 48, 4, 4},
                    {36, 52, 4, 12}, {44, 52, 4, 12}}));
            boxes.add(new Box(4, 12, -2, 4, 12, 4, 0.25f, new int[][]{
                    {48, 52, 4, 12}, {56, 52, 4, 12}, {52, 48, 4, 4}, {56, 48, 4, 4},
                    {52, 52, 4, 12}, {60, 52, 4, 12}}));
        }
        boxes.add(new Box(-4, 0, -2, 4, 12, 4, 0f, new int[][]{
                {0, 20, 4, 12}, {8, 20, 4, 12}, {4, 16, 4, 4}, {8, 16, 4, 4},
                {4, 20, 4, 12}, {12, 20, 4, 12}}));
        boxes.add(new Box(-4, 0, -2, 4, 12, 4, 0.25f, new int[][]{
                {0, 36, 4, 12}, {8, 36, 4, 12}, {4, 32, 4, 4}, {8, 32, 4, 4},
                {4, 36, 4, 12}, {12, 36, 4, 12}}));
        boxes.add(new Box(0, 0, -2, 4, 12, 4, 0f, new int[][]{
                {16, 52, 4, 12}, {24, 52, 4, 12}, {20, 48, 4, 4}, {24, 48, 4, 4},
                {20, 52, 4, 12}, {28, 52, 4, 12}}));
        boxes.add(new Box(0, 0, -2, 4, 12, 4, 0.25f, new int[][]{
                {0, 52, 4, 12}, {8, 52, 4, 12}, {4, 48, 4, 4}, {8, 48, 4, 4},
                {4, 52, 4, 12}, {12, 52, 4, 12}}));
        return boxes.toArray(new Box[0]);
    }

    // Face corner winding: (corner, u, v) per face, corners indexed
    // 0(x0y0z0) 1(x1y0z0) 2(x1y1z0) 3(x0y1z0) 4(x0y0z1) 5(x1y0z1) 6(x1y1z1) 7(x0y1z1).
    private static final int[][] FACE_CORNERS = {
            // right (x-)
            {0, 0, 1}, {4, 1, 1}, {7, 1, 0}, {3, 0, 0},
            // left (x+)
            {5, 0, 1}, {1, 1, 1}, {2, 1, 0}, {6, 0, 0},
            // top (y+)
            {3, 0, 0}, {2, 1, 0}, {6, 1, 1}, {7, 0, 1},
            // bottom (y-)
            {4, 0, 0}, {5, 1, 0}, {1, 1, 1}, {0, 0, 1},
            // front (z+)
            {4, 0, 1}, {5, 1, 1}, {6, 1, 0}, {7, 0, 0},
            // back (z-)
            {1, 0, 1}, {0, 1, 1}, {3, 1, 0}, {2, 0, 0},
    };

    // Face normals (world axes pre-rotation).
    private static final float[][] FACE_NORMALS = {
            {-1, 0, 0}, {1, 0, 0}, {0, 1, 0}, {0, -1, 0}, {0, 0, 1}, {0, 0, -1},
    };

    private static final float[] LIGHT = {-0.36f, 0.78f, 0.51f};

    // ── the skin texture ───────────────────────────────────────────────

    /** A decoded skin: ARGB pixels at 64x64 (legacy files mirrored up). */
    public static final class SkinTexture {
        final int[] pixels = new int[64 * 64];
        final boolean slim;
        final String name;

        public SkinTexture(Bitmap source, boolean slim, String name) {
            this.slim = slim;
            this.name = name;
            int w = source.getWidth();
            int h = source.getHeight();
            int scale = Math.max(1, w / 64);
            int[] raw = new int[w * h];
            source.getPixels(raw, 0, w, 0, 0, w, h);
            // Direct copy of the 64x64 grid.
            for (int y = 0; y < Math.min(h, 64 * scale); y++) {
                for (int x = 0; x < Math.min(w, 64 * scale); x++) {
                    int px = raw[y * w + x];
                    set(x / scale, y / scale, px);
                }
            }
            // Legacy 64x32: mirror the right limbs into the left slots.
            if (h <= 32 * scale) {
                mirrorLimb(raw, w, scale, new int[][]{
                        {44, 16, 4, 4, 36, 48}, {48, 16, 4, 4, 40, 48},
                        {40, 20, 4, 12, 40, 52}, {44, 20, 4, 12, 36, 52},
                        {48, 20, 4, 12, 32, 52}, {52, 20, 4, 12, 44, 52}});
                mirrorLimb(raw, w, scale, new int[][]{
                        {4, 16, 4, 4, 20, 48}, {8, 16, 4, 4, 24, 48},
                        {0, 20, 4, 12, 24, 52}, {4, 20, 4, 12, 20, 52},
                        {8, 20, 4, 12, 16, 52}, {12, 20, 4, 12, 28, 52}});
            }
        }

        private void mirrorLimb(int[] raw, int w, int scale, int[][] rects) {
            for (int[] rect : rects) {
                int sx = rect[0];
                int sy = rect[1];
                int rw = rect[2];
                int rh = rect[3];
                int dx = rect[4];
                int dy = rect[5];
                for (int y = 0; y < rh; y++) {
                    for (int x = 0; x < rw; x++) {
                        int srcX = (sx + rw - 1 - x) * scale;
                        int srcY = (sy + y) * scale;
                        set((dx + x), (dy + y), raw[srcY * w + srcX]);
                    }
                }
            }
        }

        private void set(int x, int y, int color) {
            if (x >= 0 && x < 64 && y >= 0 && y < 64) {
                pixels[y * 64 + x] = color;
            }
        }

        int sample(int x, int y, int[] rect) {
            int rx = Math.max(rect[0], Math.min(rect[0] + rect[2] - 1, x));
            int ry = Math.max(rect[1], Math.min(rect[1] + rect[3] - 1, y));
            return pixels[ry * 64 + rx];
        }
    }

    // ── state ──────────────────────────────────────────────────────────

    private SkinTexture skin;
    private Box[] boxes;
    private float yaw = 18f;
    private float pitch = 6f;
    private float zoom = 1.0f;
    private boolean headOnly;
    private long lastInteraction;
    private float lastX;
    private float lastY;
    private float pinchStartDistance;
    private float pinchStartZoom;
    private boolean dragging;
    private final Paint paint = new Paint();
    private final Path path = new Path();
    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            long idle = System.currentTimeMillis() - lastInteraction;
            if (idle > 4000 && !dragging) {
                yaw = (yaw + 0.27f) % 360f; // ~16 deg/s at 60fps
                invalidate();
            }
            postOnAnimation(this);
        }
    };

    public SkinRenderer(Context context) {
        super(context);
        boxes = playerBoxes(false);
        setClickable(true);
    }

    public void setSkin(SkinTexture texture) {
        this.skin = texture;
        this.boxes = playerBoxes(texture != null && texture.slim);
        invalidate();
    }

    /** Render just the head (the saved-skins row). */
    public void setHeadOnly(boolean headOnly) {
        this.headOnly = headOnly;
        invalidate();
    }

    // ── input ───────────────────────────────────────────────────────────

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        lastInteraction = System.currentTimeMillis();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                dragging = true;
                lastX = event.getX();
                lastY = event.getY();
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                if (event.getPointerCount() == 2) {
                    dragging = false;
                    pinchStartDistance = distance(event);
                    pinchStartZoom = zoom;
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (dragging && event.getPointerCount() == 1) {
                    float dx = event.getX() - lastX;
                    float dy = event.getY() - lastY;
                    lastX = event.getX();
                    lastY = event.getY();
                    yaw = (yaw + dx * 0.6f) % 360f;
                    pitch = Math.max(-30f, Math.min(45f, pitch - dy * 0.4f));
                    invalidate();
                } else if (event.getPointerCount() == 2) {
                    zoom = Math.max(0.6f, Math.min(1.8f,
                            pinchStartZoom * (distance(event) / pinchStartDistance)));
                    invalidate();
                }
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                dragging = false;
                return true;
            default:
                return super.onTouchEvent(event);
        }
    }

    private float distance(MotionEvent event) {
        float dx = event.getX(0) - event.getX(1);
        float dy = event.getY(0) - event.getY(1);
        return (float) Math.sqrt(dx * dx + dy * dy);
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        postOnAnimation(tick);
    }

    @Override
    protected void onDetachedFromWindow() {
        removeCallbacks(tick);
        super.onDetachedFromWindow();
    }

    // ── the render ─────────────────────────────────────────────────────

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (skin == null) {
            return;
        }
        float w = getWidth();
        float h = getHeight();
        float centerY = headOnly ? 28f : 16f;
        float unitPx = zoom * h / (headOnly ? 12f : 40f);
        float focal = unitPx * 90f;
        float cx = w / 2f;
        float cy = h / 2f;

        // Collect + transform faces.
        List<Face> faces = new ArrayList<Face>();
        int from = headOnly ? 0 : 0;
        int to = headOnly ? 2 : boxes.length;
        for (int bi = from; bi < to; bi++) {
            Box box = boxes[bi];
            float x0 = box.ox - box.inflate;
            float y0 = box.oy - box.inflate;
            float z0 = box.oz - box.inflate;
            float x1 = box.ox + box.sx + box.inflate;
            float y1 = box.oy + box.sy + box.inflate;
            float z1 = box.oz + box.sz + box.inflate;
            float[][] corners = {
                    {x0, y0, z0}, {x1, y0, z0}, {x1, y1, z0}, {x0, y1, z0},
                    {x0, y0, z1}, {x1, y0, z1}, {x1, y1, z1}, {x0, y1, z1},
            };
            for (int fi = 0; fi < 6; fi++) {
                float[] n = rotateDir(FACE_NORMALS[fi]);
                // Camera sits at (0, 0, 90) — face center to camera.
                float faceCx = (corners[FACE_CORNERS[fi * 4][0]][0]
                        + corners[FACE_CORNERS[fi * 4 + 1][0]][0]) / 2f;
                float faceCy = (corners[FACE_CORNERS[fi * 4][0]][1]
                        + corners[FACE_CORNERS[fi * 4 + 2][0]][1]) / 2f;
                float faceCz = (corners[FACE_CORNERS[fi * 4][0]][2]
                        + corners[FACE_CORNERS[fi * 4 + 1][0]][2]
                        + corners[FACE_CORNERS[fi * 4 + 2][0]][2]
                        + corners[FACE_CORNERS[fi * 4 + 3][0]][2]) / 4f;
                float[] faceCenter = rotatePoint(faceCx, faceCy, faceCz, centerY);
                float toCamX = -faceCenter[0];
                float toCamY = -faceCenter[1];
                float toCamZ = 90f - faceCenter[2];
                if (n[0] * toCamX + n[1] * toCamY + n[2] * toCamZ <= 0) {
                    continue;
                }
                Face face = new Face();
                face.depth = faceCenter[2];
                face.shade = 0.45f + 0.55f * Math.max(0f,
                        n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2]);
                for (int c = 0; c < 4; c++) {
                    int[] cornerUv = FACE_CORNERS[fi * 4 + c];
                    float[] p = rotatePoint(
                            corners[cornerUv[0]][0],
                            corners[cornerUv[0]][1],
                            corners[cornerUv[0]][2], centerY);
                    float denom = Math.max(90f - p[2], 1f);
                    face.sx[c] = cx + focal * p[0] / denom;
                    face.sy[c] = cy - focal * p[1] / denom;
                    face.u[c] = box.uv[fi][0] + cornerUv[1] * box.uv[fi][2];
                    face.v[c] = box.uv[fi][1] + cornerUv[2] * box.uv[fi][3];
                }
                face.rect = box.uv[fi];
                faces.add(face);
            }
        }

        // Painter's order: far to near.
        java.util.Collections.sort(faces);

        for (Face face : faces) {
            drawFace(canvas, face);
        }
    }

    private static final class Face implements Comparable<Face> {
        final float[] sx = new float[4];
        final float[] sy = new float[4];
        final float[] u = new float[4];
        final float[] v = new float[4];
        int[] rect;
        float depth;
        float shade;

        @Override
        public int compareTo(Face other) {
            return Float.compare(depth, other.depth);
        }
    }

    private void drawFace(Canvas canvas, Face face) {
        triangle(canvas, face, 0, 1, 2);
        triangle(canvas, face, 0, 2, 3);
    }

    private void triangle(Canvas canvas, Face face, int a, int b, int c) {
        float x0 = face.sx[a];
        float y0 = face.sy[a];
        float x1 = face.sx[b];
        float y1 = face.sy[b];
        float x2 = face.sx[c];
        float y2 = face.sy[c];
        float area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        if (Math.abs(area) < 0.01f) {
            return;
        }
        float minX = Math.min(x0, Math.min(x1, x2));
        float maxX = Math.max(x0, Math.max(x1, x2));
        float minY = Math.min(y0, Math.min(y1, y2));
        float maxY = Math.max(y0, Math.max(y1, y2));
        int sx0 = Math.max(0, (int) Math.floor(minX));
        int sy0 = Math.max(0, (int) Math.floor(minY));
        int sx1 = Math.min(getWidth() - 1, (int) Math.ceil(maxX));
        int sy1 = Math.min(getHeight() - 1, (int) Math.ceil(maxY));
        for (int py = sy0; py <= sy1; py++) {
            for (int px = sx0; px <= sx1; px++) {
                float pcx = px + 0.5f;
                float pcy = py + 0.5f;
                float w0 = ((x1 - pcx) * (y2 - pcy) - (x2 - pcx) * (y1 - pcy)) / area;
                float w1 = ((x2 - pcx) * (y0 - pcy) - (x0 - pcx) * (y2 - pcy)) / area;
                float w2 = 1f - w0 - w1;
                if (w0 < 0 || w1 < 0 || w2 < 0) {
                    continue;
                }
                float tu = w0 * face.u[a] + w1 * face.u[b] + w2 * face.u[c];
                float tv = w0 * face.v[a] + w1 * face.v[b] + w2 * face.v[c];
                int color = skin.sample((int) tu, (int) tv, face.rect);
                int alpha = (color >>> 24);
                if (alpha < 8) {
                    continue;
                }
                int shade = (int) (face.shade * 256f);
                int r = clampChannel((color >> 16) & 0xFF, shade);
                int g = clampChannel((color >> 8) & 0xFF, shade);
                int bl = clampChannel(color & 0xFF, shade);
                paint.setARGB(alpha, r, g, bl);
                canvas.drawPoint(px, py, paint);
            }
        }
    }

    private static int clampChannel(int channel, int shade) {
        int value = channel * shade / 256;
        return value > 255 ? 255 : value;
    }

    // ── the camera math (desktop render_boxes) ────────────────────────

    private float[] rotatePoint(float x, float y, float z, float centerY) {
        float rad = (float) Math.toRadians(yaw);
        float cosY = (float) Math.cos(rad);
        float sinY = (float) Math.sin(rad);
        float x1 = x * cosY + z * sinY;
        float z1 = -x * sinY + z * cosY;
        float yShift = y - centerY;
        float radP = (float) Math.toRadians(pitch);
        float cosP = (float) Math.cos(radP);
        float sinP = (float) Math.sin(radP);
        float y2 = yShift * cosP - z1 * sinP;
        float z2 = yShift * sinP + z1 * cosP;
        return new float[]{x1, y2 + centerY, z2};
    }

    private float[] rotateDir(float[] n) {
        float rad = (float) Math.toRadians(yaw);
        float cosY = (float) Math.cos(rad);
        float sinY = (float) Math.sin(rad);
        float x1 = n[0] * cosY + n[2] * sinY;
        float z1 = -n[0] * sinY + n[2] * cosY;
        float radP = (float) Math.toRadians(pitch);
        float cosP = (float) Math.cos(radP);
        float sinP = (float) Math.sin(radP);
        float y2 = n[1] * cosP - z1 * sinP;
        float z2 = n[1] * sinP + z1 * cosP;
        return new float[]{x1, y2, z2};
    }
}
