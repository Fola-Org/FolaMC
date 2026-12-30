package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.Interpolator;
import android.view.animation.PathInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.R;

import java.io.BufferedReader;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The declarative XML screen system — the 1:1 Android port of the
 * desktop's folamc_ui_kit::xml (schema.rs + render.rs + motion.rs).
 *
 * A screen file is an XML document: one {@code <Screen>} root with an
 * inline motion-token table ({@code <Motion><Token/>}), one-shot
 * self-timed entrances ({@code <Animate>}), host-driven transitions
 * ({@code <Transition>}) and a body of {@code <div>} nodes that carry
 * layout (flex/items/justify/gap/padding/width/height/grow), paint
 * (tonal/on color roles, radius, opacity), content (text, icon, slot,
 * spacer) and motion references (animate/transition) as attributes.
 *
 * The renderer turns a parsed screen into an Android view tree: div →
 * LinearLayout, text → TextView on the M3 type scale, icon → the
 * drawable of the same Material Symbol name, spacer → a weight-1 view,
 * slot → a host-supplied view. Desktop design px map to dp here (the
 * mobile target density HDPI 240 scales them 1.5x, like every dp in
 * the launcher).
 *
 * Two motion channels, exactly like the desktop:
 * - {@code <Animate>} — self-timed: the node enters with the token's
 *   bezier + duration + delay, interpolating opacity/offset/radius/
 *   width/height.
 * - {@code <Transition>} — host-timed: the owning view samples any
 *   progress and publishes it with {@link #set(String, float)}; the
 *   renderer applies the same interpolation at that progress.
 *
 * The same screen files ship in res/raw (byte-identical with the
 * desktop's), parsed by the mini reader below — pure Java, so the
 * device and the render harness run the exact same code.
 */
public final class XmlScreen {

    // ----------------------------------------------------------------
    // Doc model (schema.rs)

    /** The root {@code <Screen>} element. */
    static final class Screen {
        String name = "";
        String align = "";
        String background = "";
        final List<Token> tokens = new ArrayList<Token>();
        final List<Animate> animates = new ArrayList<Animate>();
        final List<Transition> transitions = new ArrayList<Transition>();
        final List<Node> divs = new ArrayList<Node>();
    }

    /** One M3 Expressive motion token. */
    static final class Token {
        String name = "";
        long durationMs;
        float[] bezier;      // x1,y1,x2,y2
        long springResponse;
        float springDamping;
    }

    /** {@code <Animate>} — a self-timed entrance. */
    static final class Animate {
        String id = "";
        String token = "";
        long delayMs;
        float[] opacity, offsetX, offsetY, radius, width, height;
    }

    /** {@code <Transition>} — a host-driven morph. */
    static final class Transition {
        String id = "";
        String token = "";
        float[] opacity, offsetX, offsetY, radius, width, height;
    }

    /** One {@code <div>} node — the universal element. */
    static final class Node {
        String id = "";
        String text = "";
        String icon = "";
        String slot = "";
        String spacer = "";
        String flex = "";
        String items = "";
        String justify = "";
        String gap = "";
        String padding = "";
        String paddingX = "";
        String paddingY = "";
        String width = "";
        String height = "";
        String size = "";
        String minHeight = "";
        String minWidth = "";
        String maxWidth = "";
        String grow = "";
        String marginTop = "";
        String marginBottom = "";
        String radius = "";
        String clip = "";
        String overflow = "";
        String truncate = "";
        String opacity = "";
        String tonal = "";
        String tonalHex = "";
        String on = "";
        String onHex = "";
        String role = "";
        String textSize = "";
        String lineHeight = "";
        String weight = "";
        String iconSize = "";
        String animate = "";
        String transition = "";
        final List<Node> children = new ArrayList<Node>();
    }

    // ----------------------------------------------------------------
    // The mini XML reader (quick-xml's stand-in — same on device + harness)

    /** One parsed element: name, attributes, children, self-closing flag. */
    private static final class Element {
        String name;
        final Map<String, String> attrs = new HashMap<String, String>();
        final List<Element> children = new ArrayList<Element>();
    }

    /**
     * Read an XML document into Elements. Supports declarations,
     * comments, quoted attributes and self-closing tags — the shape of
     * every screen file. Comments inside attribute values never appear
     * in these files; text content is not used (text is an attribute).
     */
    private static Element readXml(InputStream in) throws Exception {
        StringBuilder sb = new StringBuilder();
        BufferedReader reader = new BufferedReader(
                new InputStreamReader(in, StandardCharsets.UTF_8));
        try {
            String line;
            while ((line = reader.readLine()) != null) {
                sb.append(line).append('\n');
            }
        } finally {
            reader.close();
        }
        String xml = sb.toString();
        int i = 0;
        int n = xml.length();
        Element root = null;
        final ArrayList<Element> stack = new ArrayList<Element>();
        while (i < n) {
            char c = xml.charAt(i);
            if (c != '<') {
                i++;
                continue;
            }
            if (xml.startsWith("<?", i)) {
                int end = xml.indexOf("?>", i);
                if (end < 0) {
                    throw new IllegalStateException("unterminated declaration");
                }
                i = end + 2;
                continue;
            }
            if (xml.startsWith("<!--", i)) {
                int end = xml.indexOf("-->", i);
                if (end < 0) {
                    throw new IllegalStateException("unterminated comment");
                }
                i = end + 3;
                continue;
            }
            int close = xml.indexOf('>', i);
            if (close < 0) {
                throw new IllegalStateException("unterminated tag");
            }
            String tag = xml.substring(i + 1, close).trim();
            i = close + 1;
            if (tag.startsWith("/")) {
                if (!stack.isEmpty()) {
                    stack.remove(stack.size() - 1);
                }
                continue;
            }
            boolean selfClosing = tag.endsWith("/");
            if (selfClosing) {
                tag = tag.substring(0, tag.length() - 1).trim();
            }
            Element element = new Element();
            // split name off the front, then parse key="value" pairs
            int space = 0;
            while (space < tag.length()
                    && !Character.isWhitespace(tag.charAt(space))) {
                space++;
            }
            element.name = tag.substring(0, space);
            String rest = tag.substring(space).trim();
            int p = 0;
            while (p < rest.length()) {
                while (p < rest.length() && Character.isWhitespace(rest.charAt(p))) {
                    p++;
                }
                int eq = rest.indexOf('=', p);
                if (eq < 0) {
                    break;
                }
                String key = rest.substring(p, eq).trim();
                p = eq + 1;
                while (p < rest.length() && Character.isWhitespace(rest.charAt(p))) {
                    p++;
                }
                if (p >= rest.length() || rest.charAt(p) != '"') {
                    break;
                }
                int valueEnd = rest.indexOf('"', p + 1);
                if (valueEnd < 0) {
                    throw new IllegalStateException("unterminated attribute value");
                }
                element.attrs.put(key, rest.substring(p + 1, valueEnd));
                p = valueEnd + 1;
            }
            if (root == null) {
                root = element;
            } else if (!stack.isEmpty()) {
                stack.get(stack.size() - 1).children.add(element);
            }
            if (!selfClosing) {
                stack.add(element);
            }
        }
        if (root == null) {
            throw new IllegalStateException("no root element");
        }
        return root;
    }

    // ----------------------------------------------------------------
    // The screen

    private final Screen doc;
    private final Map<String, Token> tokens = new HashMap<String, Token>();
    private final Map<String, Animate> animateSpecs = new HashMap<String, Animate>();
    private final Map<String, Transition> transitionSpecs =
            new HashMap<String, Transition>();
    /** Host-supplied interactive views, keyed by slot id. */
    private final Map<String, View> slots = new HashMap<String, View>();
    /** Host-published transition progress, keyed by transition id. */
    private final Map<String, Float> channels = new HashMap<String, Float>();
    /** Views bound to a transition id (for {@link #set}). */
    private final Map<String, List<View>> transitionViews =
            new HashMap<String, List<View>>();
    /** The host activity (dp conversion for desktop-px offsets). */
    private final Activity activity;

    private XmlScreen(Screen doc, Activity activity) {
        this.doc = doc;
        this.activity = activity;
        for (String[] builtin : BUILTIN_TOKENS) {
            Token token = new Token();
            token.name = builtin[0];
            token.durationMs = Long.parseLong(builtin[1]);
            token.bezier = new float[]{
                    Float.parseFloat(builtin[2]), Float.parseFloat(builtin[3]),
                    Float.parseFloat(builtin[4]), Float.parseFloat(builtin[5])};
            token.springResponse = Long.parseLong(builtin[1]);
            token.springDamping = Float.parseFloat(builtin[6]);
            tokens.put(token.name, token);
        }
        for (Token token : doc.tokens) {
            mergeToken(token);
        }
        for (Animate spec : doc.animates) {
            animateSpecs.put(spec.id, spec);
        }
        for (Transition spec : doc.transitions) {
            transitionSpecs.put(spec.id, spec);
        }
    }

    /** Overlay a declared token on the built-in table (gaps filled). */
    private void mergeToken(Token declared) {
        Token fallback = tokens.containsKey(declared.name)
                ? tokens.get(declared.name) : tokens.get("expressive_default_spatial");
        Token merged = new Token();
        merged.name = declared.name;
        merged.durationMs = declared.durationMs > 0
                ? declared.durationMs : fallback.durationMs;
        merged.bezier = declared.bezier != null ? declared.bezier : fallback.bezier;
        merged.springResponse = declared.springResponse > 0
                ? declared.springResponse : merged.durationMs;
        merged.springDamping = declared.springDamping > 0
                ? declared.springDamping : fallback.springDamping;
        tokens.put(merged.name, merged);
    }

    /** The desktop's BUILTIN_TOKENS table (motion.rs), name/duration/bezier/damping. */
    private static final String[][] BUILTIN_TOKENS = {
            {"expressive_fast_spatial", "350", "0.42", "1.67", "0.21", "0.90", "0.80"},
            {"expressive_default_spatial", "500", "0.38", "1.21", "0.22", "1.00", "0.80"},
            {"expressive_slow_spatial", "650", "0.39", "1.29", "0.35", "0.98", "0.80"},
            {"expressive_fast_effects", "150", "0.31", "0.94", "0.34", "1.00", "1.00"},
            {"expressive_bouncy_spatial", "600", "0.34", "1.56", "0.28", "1.00", "0.65"},
    };

    // ------------------------------------------------------------ parse

    /**
     * Deserialize a screen from a raw resource; null when the resource
     * cannot be read or the document is malformed (the caller falls back
     * to its hand-built layout — the desktop's unwrap_or_default rule).
     */
    public static XmlScreen parse(Activity activity, int rawRes) {
        InputStream in = null;
        try {
            in = activity.getResources().openRawResource(rawRes);
            return fromElement(activity, readXml(in));
        } catch (Throwable malformed) {
            return null;
        } finally {
            if (in != null) {
                try {
                    in.close();
                } catch (Exception ignored) {
                    // read finished or failed cleanly
                }
            }
        }
    }

    /** Element tree → the typed screen (mirrors serde's deserialize). */
    private static XmlScreen fromElement(Activity activity, Element root) {
        if (!"Screen".equals(root.name)) {
            return null;
        }
        Screen doc = new Screen();
        doc.name = root.attrs.containsKey("name") ? root.attrs.get("name") : "";
        doc.align = root.attrs.containsKey("align") ? root.attrs.get("align") : "";
        doc.background = root.attrs.containsKey("background")
                ? root.attrs.get("background") : "";
        for (Element child : root.children) {
            if ("Motion".equals(child.name)) {
                for (Element t : child.children) {
                    if (!"Token".equals(t.name)) {
                        continue;
                    }
                    Token token = new Token();
                    token.name = t.attrs.containsKey("name") ? t.attrs.get("name") : "";
                    token.durationMs = number(t.attrs, "duration", 0L);
                    token.bezier = parseBezier(t.attrs.containsKey("bezier")
                            ? t.attrs.get("bezier") : null);
                    token.springResponse = 0;
                    float[] spring = parseBezier(t.attrs.containsKey("spring")
                            ? t.attrs.get("spring") : null);
                    if (spring != null) {
                        token.springResponse = (long) spring[0];
                        token.springDamping = spring.length > 1 ? spring[1] : 0f;
                    }
                    doc.tokens.add(token);
                }
            } else if ("Animate".equals(child.name)) {
                Animate spec = new Animate();
                spec.id = child.attrs.containsKey("id") ? child.attrs.get("id") : "";
                spec.token = child.attrs.containsKey("token") ? child.attrs.get("token") : "";
                spec.delayMs = number(child.attrs, "delay", 0L);
                spec.opacity = parseSpan(child.attrs.containsKey("opacity")
                        ? child.attrs.get("opacity") : null);
                spec.offsetX = parseSpan(child.attrs.containsKey("offset_x")
                        ? child.attrs.get("offset_x") : null);
                spec.offsetY = parseSpan(child.attrs.containsKey("offset_y")
                        ? child.attrs.get("offset_y") : null);
                spec.radius = parseSpan(child.attrs.containsKey("radius")
                        ? child.attrs.get("radius") : null);
                spec.width = parseSpan(child.attrs.containsKey("width")
                        ? child.attrs.get("width") : null);
                spec.height = parseSpan(child.attrs.containsKey("height")
                        ? child.attrs.get("height") : null);
                doc.animates.add(spec);
            } else if ("Transition".equals(child.name)) {
                Transition spec = new Transition();
                spec.id = child.attrs.containsKey("id") ? child.attrs.get("id") : "";
                spec.token = child.attrs.containsKey("token") ? child.attrs.get("token") : "";
                spec.opacity = parseSpan(child.attrs.containsKey("opacity")
                        ? child.attrs.get("opacity") : null);
                spec.offsetX = parseSpan(child.attrs.containsKey("offset_x")
                        ? child.attrs.get("offset_x") : null);
                spec.offsetY = parseSpan(child.attrs.containsKey("offset_y")
                        ? child.attrs.get("offset_y") : null);
                spec.radius = parseSpan(child.attrs.containsKey("radius")
                        ? child.attrs.get("radius") : null);
                spec.width = parseSpan(child.attrs.containsKey("width")
                        ? child.attrs.get("width") : null);
                spec.height = parseSpan(child.attrs.containsKey("height")
                        ? child.attrs.get("height") : null);
                doc.transitions.add(spec);
            } else if ("div".equals(child.name)) {
                doc.divs.add(nodeFromElement(child));
            }
        }
        return new XmlScreen(doc, activity);
    }

    private static Node nodeFromElement(Element element) {
        Node node = new Node();
        Map<String, String> a = element.attrs;
        node.id = a.containsKey("id") ? a.get("id") : "";
        node.text = a.containsKey("text") ? a.get("text") : "";
        node.icon = a.containsKey("icon") ? a.get("icon") : "";
        node.slot = a.containsKey("slot") ? a.get("slot") : "";
        node.spacer = a.containsKey("spacer") ? a.get("spacer") : "";
        node.flex = a.containsKey("flex") ? a.get("flex") : "";
        node.items = a.containsKey("items") ? a.get("items") : "";
        node.justify = a.containsKey("justify") ? a.get("justify") : "";
        node.gap = a.containsKey("gap") ? a.get("gap") : "";
        node.padding = a.containsKey("padding") ? a.get("padding") : "";
        node.paddingX = a.containsKey("padding_x") ? a.get("padding_x") : "";
        node.paddingY = a.containsKey("padding_y") ? a.get("padding_y") : "";
        node.width = a.containsKey("width") ? a.get("width") : "";
        node.height = a.containsKey("height") ? a.get("height") : "";
        node.size = a.containsKey("size") ? a.get("size") : "";
        node.minHeight = a.containsKey("min_height") ? a.get("min_height") : "";
        node.minWidth = a.containsKey("min_width") ? a.get("min_width") : "";
        node.maxWidth = a.containsKey("max_width") ? a.get("max_width") : "";
        node.grow = a.containsKey("grow") ? a.get("grow") : "";
        node.marginTop = a.containsKey("margin_top") ? a.get("margin_top") : "";
        node.marginBottom = a.containsKey("margin_bottom") ? a.get("margin_bottom") : "";
        node.radius = a.containsKey("radius") ? a.get("radius") : "";
        node.clip = a.containsKey("clip") ? a.get("clip") : "";
        node.overflow = a.containsKey("overflow") ? a.get("overflow") : "";
        node.truncate = a.containsKey("truncate") ? a.get("truncate") : "";
        node.opacity = a.containsKey("opacity") ? a.get("opacity") : "";
        node.tonal = a.containsKey("tonal") ? a.get("tonal") : "";
        node.tonalHex = a.containsKey("tonal_hex") ? a.get("tonal_hex") : "";
        node.on = a.containsKey("on") ? a.get("on") : "";
        node.onHex = a.containsKey("on_hex") ? a.get("on_hex") : "";
        node.role = a.containsKey("role") ? a.get("role") : "";
        node.textSize = a.containsKey("text_size") ? a.get("text_size") : "";
        node.lineHeight = a.containsKey("line_height") ? a.get("line_height") : "";
        node.weight = a.containsKey("weight") ? a.get("weight") : "";
        node.iconSize = a.containsKey("icon_size") ? a.get("icon_size") : "";
        node.animate = a.containsKey("animate") ? a.get("animate") : "";
        node.transition = a.containsKey("transition") ? a.get("transition") : "";
        for (Element child : element.children) {
            if ("div".equals(child.name)) {
                node.children.add(nodeFromElement(child));
            }
        }
        return node;
    }

    // ------------------------------------------------------------ helpers

    private static long number(Map<String, String> attrs, String key, long fallback) {
        String raw = attrs.get(key);
        if (raw == null || raw.trim().isEmpty()) {
            return fallback;
        }
        try {
            return (long) Double.parseDouble(raw.trim());
        } catch (NumberFormatException bad) {
            return fallback;
        }
    }

    private static float numberF(String raw) {
        if (raw == null || raw.trim().isEmpty()) {
            return Float.NaN;
        }
        try {
            return Float.parseFloat(raw.trim());
        } catch (NumberFormatException bad) {
            return Float.NaN;
        }
    }

    /** `from:to` span parser (schema.rs NodeDoc::span). */
    private static float[] parseSpan(String raw) {
        if (raw == null || raw.trim().isEmpty()) {
            return null;
        }
        int colon = raw.indexOf(':');
        if (colon < 0) {
            return null;
        }
        try {
            return new float[]{
                    Float.parseFloat(raw.substring(0, colon).trim()),
                    Float.parseFloat(raw.substring(colon + 1).trim())};
        } catch (NumberFormatException bad) {
            return null;
        }
    }

    private static float[] parseBezier(String raw) {
        if (raw == null || raw.trim().isEmpty()) {
            return null;
        }
        String[] parts = raw.split(",");
        if (parts.length < 2) {
            return null;
        }
        try {
            float[] out = new float[parts.length];
            for (int i = 0; i < parts.length; i++) {
                out[i] = Float.parseFloat(parts[i].trim());
            }
            return out;
        } catch (NumberFormatException bad) {
            return null;
        }
    }

    /** Boolean attribute helper (`true`/`1`/`yes`). */
    private static boolean flag(String raw) {
        String value = raw == null ? "" : raw.trim();
        return "true".equals(value) || "1".equals(value) || "yes".equals(value);
    }

    // ------------------------------------------------------------ host API

    /** The screen's {@code name} attribute. */
    public String name() {
        return doc.name;
    }

    /** Supply the view a {@code slot="..."} node renders. */
    public void slot(String id, View view) {
        slots.put(id, view);
    }

    /** Publish a {@code <Transition>} progress value (0 = start, 1 = end). */
    public void set(String id, float progress) {
        float clamped = Math.max(0f, Math.min(1f, progress));
        channels.put(id, clamped);
        Transition spec = transitionSpecs.get(id);
        List<View> views = transitionViews.get(id);
        if (spec == null || views == null) {
            return;
        }
        for (View view : views) {
            applyTransition(activity, view, spec, clamped);
        }
    }

    // ------------------------------------------------------------ render

    /** Render the screen (the desktop's XmlScreen::render). */
    public View render(Activity activity) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        FrameLayout root = new FrameLayout(activity);
        // The desktop paints a background ONLY when the screen declares
        // one — a screen rendered into a host card (the login welcome
        // page) must stay transparent so the card's surface shows
        // through instead of a page-colored panel seam.
        int background = colorRole(theme, doc.background);
        if (background != 0) {
            root.setBackgroundColor(background);
        }
        LinearLayout column = Ui.column(activity, 0);
        if ("center".equals(doc.align)) {
            // The desktop's align=center is items_center + justify_center
            // on a size_full root: the column FILLS the root so the
            // centered children center on the screen, not its top-left
            // corner.
            column.setGravity(Gravity.CENTER);
        } else if ("stretch".equals(doc.align)) {
            column.setGravity(Gravity.FILL_HORIZONTAL | Gravity.TOP);
        }
        boolean anyGrow = false;
        for (Node child : doc.divs) {
            View view = node(activity, child, theme);
            LinearLayout.LayoutParams lp = childLayoutParams(activity, child);
            column.addView(view, lp);
            if (!Float.isNaN(numberF(child.grow)) && numberF(child.grow) > 0) {
                anyGrow = true;
            }
        }
        boolean fill = anyGrow || "center".equals(doc.align);
        root.addView(column, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                fill ? ViewGroup.LayoutParams.MATCH_PARENT
                        : ViewGroup.LayoutParams.WRAP_CONTENT));
        return root;
    }

    /**
     * The layout params a screen-body child renders with inside the
     * root column (fixed dp sizes, grow weight, margins).
     */
    private LinearLayout.LayoutParams childLayoutParams(Activity activity, Node node) {
        return childLayoutParams(activity, node, false);
    }

    /**
     * Flexbox main-axis semantics: a column's children stretch across it
     * (the desktop's div default), a ROW's children hug their content —
     * an unweighted MATCH_PARENT child in a row would eat the whole row
     * and shove its siblings off-screen (the login logo row's label
     * landed past the card edge). An explicit width/size/grow always
     * wins over either default.
     */
    private LinearLayout.LayoutParams childLayoutParams(Activity activity, Node node,
                                                        boolean rowParent) {
        float width = numberF(node.width);
        float size = numberF(node.size);
        float grow = numberF(node.grow);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                rowParent ? ViewGroup.LayoutParams.WRAP_CONTENT
                        : ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
        if (!Float.isNaN(width)) {
            lp.width = Ui.dp(activity, (int) width);
        } else if (!Float.isNaN(size)) {
            lp.width = Ui.dp(activity, (int) size);
        }
        float height = numberF(node.height);
        if (!Float.isNaN(height)) {
            lp.height = Ui.dp(activity, (int) height);
        } else if (!Float.isNaN(size)) {
            lp.height = Ui.dp(activity, (int) size);
        }
        if (!Float.isNaN(grow) && grow > 0) {
            lp.width = rowParent ? 0 : ViewGroup.LayoutParams.MATCH_PARENT;
            lp.weight = grow;
        }
        float marginTop = numberF(node.marginTop);
        if (!Float.isNaN(marginTop)) {
            lp.topMargin = Ui.dp(activity, (int) marginTop);
        }
        float marginBottom = numberF(node.marginBottom);
        if (!Float.isNaN(marginBottom)) {
            lp.bottomMargin = Ui.dp(activity, (int) marginBottom);
        }
        return lp;
    }

    /** One node → one view (the desktop's XmlScreen::node). */
    private View node(Activity activity, Node node, FolaTheme.Spec theme) {
        // Host slot: wrap in the node's own container so its layout attrs
        // (width/height/padding/tonal) still apply.
        View slotView = null;
        if (node.slot != null && !node.slot.isEmpty()) {
            slotView = slots.remove(node.slot);
        }
        boolean hasChildren = !node.children.isEmpty();
        boolean hasIcon = node.icon != null && !node.icon.isEmpty();
        boolean hasText = node.text != null && !node.text.isEmpty();
        boolean isSpacer = flag(node.spacer);

        // A bare text node renders as a TextView directly.
        if (hasText && !hasChildren && !hasIcon && slotView == null && !isSpacer) {
            TextView text = textView(activity, node, theme);
            applyCommon(activity, text, node, theme);
            registerTransition(text, node);
            runAnimate(activity, text, node);
            return text;
        }

        // A bare icon node renders as an ImageView directly.
        if (hasIcon && !hasChildren && !hasText && slotView == null && !isSpacer) {
            ImageView icon = iconView(activity, node, theme);
            applyCommon(activity, icon, node, theme);
            registerTransition(icon, node);
            runAnimate(activity, icon, node);
            return icon;
        }

        // A spacer grows in the main axis.
        if (isSpacer) {
            View spacer = new View(activity);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
            spacer.setLayoutParams(lp);
            return spacer;
        }

        // Everything else is a container.
        boolean row = "row".equals(node.flex);
        LinearLayout container = row
                ? Ui.row(activity, 0) : Ui.column(activity, 0);
        if (node.flex.isEmpty() && hasChildren) {
            container = Ui.column(activity, 0);
        }
        applyItems(container, node.items, row);
        applyJustify(container, node.justify, row);

        // The flex gap (the desktop's gap property) rides every child
        // after the first: a column grows top margins, a row trailing
        // margins. Without it the declared spacing silently collapsed —
        // the login actions column stacked its two pills flush.
        float gap = numberF(node.gap);
        int gapPx = (Float.isNaN(gap) || gap <= 0)
                ? 0 : Ui.dp(activity, (int) gap);
        int laidOut = 0;

        // paint + padding + static opacity
        int tonal = tonalColor(theme, node);
        float radius = radiusValue(node.radius);
        if (tonal != 0 || !Float.isNaN(radius)) {
            GradientDrawable shape = new GradientDrawable();
            if (tonal != 0) {
                shape.setColor(tonal);
            } else {
                shape.setColor(android.graphics.Color.TRANSPARENT);
            }
            if (!Float.isNaN(radius)) {
                // A desktop design px, like every other length here.
                shape.setCornerRadius(Ui.dp(activity, (int) radius));
            }
            container.setBackground(shape);
        }
        applyPadding(activity, container, node);
        float staticOpacity = numberF(node.opacity);
        if (!Float.isNaN(staticOpacity)) {
            container.setAlpha(Math.max(0f, Math.min(1f, staticOpacity)));
        }

        // children — icon first, then child nodes, then text, then slot
        if (hasIcon) {
            LinearLayout.LayoutParams iconLp = iconLayoutParams(activity, node);
            if (laidOut > 0 && gapPx > 0) {
                applyGap(iconLp, row, gapPx);
            }
            container.addView(iconView(activity, node, theme), iconLp);
            laidOut++;
        }
        for (Node child : node.children) {
            View childView = node(activity, child, theme);
            LinearLayout.LayoutParams childLp = childLayoutParams(activity, child, row);
            if (laidOut > 0 && gapPx > 0) {
                applyGap(childLp, row, gapPx);
            }
            // A centered column centers its text children's GLYPHS too:
            // a column child stretches full width (the flex default), and
            // the desktop's items=center centers the hugging text block —
            // without this the stretched TextView left-aligns the glyph.
            if (!row && childView instanceof TextView
                    && (container.getGravity() & Gravity.CENTER_HORIZONTAL) != 0) {
                TextView childText = (TextView) childView;
                childText.setGravity(Gravity.CENTER_HORIZONTAL
                        | (childText.getGravity() & Gravity.VERTICAL_GRAVITY_MASK));
            }
            container.addView(childView, childLp);
            laidOut++;
        }
        if (hasText) {
            TextView text = textView(activity, node, theme);
            LinearLayout.LayoutParams textLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            if (laidOut > 0 && gapPx > 0) {
                applyGap(textLp, row, gapPx);
            }
            if (!row && (container.getGravity() & Gravity.CENTER_HORIZONTAL) != 0) {
                text.setGravity(Gravity.CENTER_HORIZONTAL
                        | (text.getGravity() & Gravity.VERTICAL_GRAVITY_MASK));
            }
            container.addView(text, textLp);
            laidOut++;
        }
        if (slotView != null) {
            LinearLayout.LayoutParams slotLp = slotLayoutParams(activity, node, row);
            if (laidOut > 0 && gapPx > 0) {
                applyGap(slotLp, row, gapPx);
            }
            if (node.width.isEmpty() && node.height.isEmpty()
                    && slotView.getLayoutParams() instanceof LinearLayout.LayoutParams
                    && (slotLp.width == ViewGroup.LayoutParams.WRAP_CONTENT
                    || slotLp.height == ViewGroup.LayoutParams.WRAP_CONTENT)) {
                LinearLayout.LayoutParams own =
                        (LinearLayout.LayoutParams) slotView.getLayoutParams();
                if (own.width != ViewGroup.LayoutParams.WRAP_CONTENT
                        || own.height != ViewGroup.LayoutParams.WRAP_CONTENT
                        || own.gravity != 0) {
                    slotLp = own;
                }
            }
            if (slotLp.width != ViewGroup.LayoutParams.MATCH_PARENT
                    && slotLp.width != ViewGroup.LayoutParams.WRAP_CONTENT
                    && slotView.getLayoutParams() != null
                    && slotView.getLayoutParams().width == ViewGroup.LayoutParams.MATCH_PARENT) {
                // A slot wanting MATCH_PARENT needs a wrapper (the parent
                // container is vertical with WRAP_CONTENT height).
                FrameLayout wrapper = new FrameLayout(activity);
                wrapper.addView(slotView, new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT));
                container.addView(wrapper, slotLp);
            } else {
                container.addView(slotView, slotLp);
            }
        }

        applyCommon(activity, container, node, theme);
        registerTransition(container, node);
        runAnimate(activity, container, node);
        return container;
    }

    /** Shared post-build application (min sizes, clip, truncate). */
    private void applyCommon(Activity activity, View view, Node node,
                             FolaTheme.Spec theme) {
        float minWidth = numberF(node.minWidth);
        float minHeight = numberF(node.minHeight);
        if (!Float.isNaN(minWidth)) {
            view.setMinimumWidth(Ui.dp(activity, (int) minWidth));
        }
        if (!Float.isNaN(minHeight)) {
            view.setMinimumHeight(Ui.dp(activity, (int) minHeight));
        }
        if (flag(node.truncate) && view instanceof TextView) {
            TextView text = (TextView) view;
            text.setSingleLine(true);
            text.setEllipsize(android.text.TextUtils.TruncateAt.END);
        }
        if (flag(node.clip) || flag(node.overflow)) {
            // The clip wears the node's own radius (design dp; "full" is a
            // pill) — width / 2 would round every card into a capsule.
            float clipRadius = radiusValue(node.radius);
            if (Float.isNaN(clipRadius)) {
                clipRadius = 0f;
            } else if (clipRadius >= 999f) {
                clipRadius = Float.MAX_VALUE;
            } else {
                clipRadius = Ui.dp(activity, (int) clipRadius);
            }
            final float radius = clipRadius;
            try {
                view.setClipToOutline(true);
                view.setOutlineProvider(new android.view.ViewOutlineProvider() {
                    @Override
                    public void getOutline(View view, android.graphics.Outline outline) {
                        // A pill: half the shorter side.
                        float r = radius == Float.MAX_VALUE
                                ? Math.min(view.getWidth(), view.getHeight()) / 2f : radius;
                        outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), r);
                    }
                });
            } catch (Throwable noOutline) {
                // devices below the outline API keep the flat corners
            }
        }
    }

    private LinearLayout.LayoutParams iconLayoutParams(Activity activity, Node node) {
        float iconSize = numberF(node.iconSize);
        int size = Ui.dp(activity, (int) (Float.isNaN(iconSize) ? 20f : iconSize));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(size, size);
        float gap = numberF(node.gap);
        if (!Float.isNaN(gap) && gap > 0) {
            lp.rightMargin = Ui.dp(activity, (int) gap);
        }
        return lp;
    }

    private LinearLayout.LayoutParams slotLayoutParams(Activity activity, Node node,
                                                       boolean rowParent) {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        // A slot in a column stretches across it like any other div (the
        // desktop's flexbox default) — the declarative login pills fill
        // the card's width instead of hugging their labels.
        if (!rowParent) {
            lp.width = ViewGroup.LayoutParams.MATCH_PARENT;
        }
        float width = numberF(node.width);
        if (!Float.isNaN(width)) {
            lp.width = Ui.dp(activity, (int) width);
        }
        float height = numberF(node.height);
        if (!Float.isNaN(height)) {
            lp.height = Ui.dp(activity, (int) height);
        }
        float grow = numberF(node.grow);
        if (!Float.isNaN(grow) && grow > 0) {
            lp.width = 0;
            lp.weight = grow;
        }
        return lp;
    }

    /** The flex gap rides every child after the first (its leading margin). */
    private static void applyGap(LinearLayout.LayoutParams lp, boolean row, int gapPx) {
        if (row) {
            lp.leftMargin += gapPx;
        } else {
            lp.topMargin += gapPx;
        }
    }

    /** The M3 cross-axis alignment (items). */
    private void applyItems(LinearLayout container, String items, boolean row) {
        int gravity;
        if ("center".equals(items)) {
            gravity = row ? Gravity.CENTER_VERTICAL : Gravity.CENTER_HORIZONTAL;
        } else if ("end".equals(items)) {
            gravity = row ? Gravity.BOTTOM : Gravity.RIGHT;
        } else if ("stretch".equals(items)) {
            gravity = row ? Gravity.FILL_VERTICAL : Gravity.FILL;
        } else if ("baseline".equals(items)) {
            gravity = row ? Gravity.CENTER_VERTICAL : Gravity.LEFT;
        } else { // start / default
            gravity = row ? Gravity.TOP : Gravity.LEFT;
        }
        container.setGravity(gravity);
    }

    /** The M3 main-axis distribution (justify). */
    private void applyJustify(LinearLayout container, String justify, boolean row) {
        if ("center".equals(justify)) {
            container.setGravity(container.getGravity()
                    | (row ? Gravity.CENTER_HORIZONTAL : Gravity.CENTER_VERTICAL));
        } else if ("end".equals(justify)) {
            container.setGravity(container.getGravity()
                    | (row ? Gravity.RIGHT : Gravity.BOTTOM));
        }
        // start/between/around/evenly keep the column's default top flow —
        // the screens the launcher renders distribute through spacers.
    }

    private void applyPadding(Activity activity, LinearLayout container, Node node) {
        float all = numberF(node.padding);
        float px = numberF(node.paddingX);
        float py = numberF(node.paddingY);
        int left = 0, top = 0, right = 0, bottom = 0;
        if (!Float.isNaN(all)) {
            // "l,t,r,b" or a single value
            String raw = node.padding.trim();
            String[] parts = raw.split(",");
            if (parts.length >= 4) {
                try {
                    left = Ui.dp(activity, (int) Float.parseFloat(parts[0].trim()));
                    top = Ui.dp(activity, (int) Float.parseFloat(parts[1].trim()));
                    right = Ui.dp(activity, (int) Float.parseFloat(parts[2].trim()));
                    bottom = Ui.dp(activity, (int) Float.parseFloat(parts[3].trim()));
                } catch (NumberFormatException bad) {
                    // padding stays zero — the malformed value is skipped
                }
            } else {
                left = top = right = bottom = Ui.dp(activity, (int) all);
            }
        }
        if (!Float.isNaN(px)) {
            left = right = Ui.dp(activity, (int) px);
        }
        if (!Float.isNaN(py)) {
            top = bottom = Ui.dp(activity, (int) py);
        }
        if (left != 0 || top != 0 || right != 0 || bottom != 0) {
            container.setPadding(left, top, right, bottom);
        }
    }

    private float radiusValue(String radius) {
        if (radius == null || radius.trim().isEmpty()) {
            return Float.NaN;
        }
        if (radius.trim().equalsIgnoreCase("full")) {
            return 999f;
        }
        return numberF(radius);
    }

    private int tonalColor(FolaTheme.Spec theme, Node node) {
        int role = colorRole(theme, node.tonal);
        if (role != 0) {
            return role;
        }
        if (node.tonalHex != null && !node.tonalHex.trim().isEmpty()) {
            try {
                String hex = node.tonalHex.trim();
                if (!hex.startsWith("#")) {
                    hex = "#" + hex;
                }
                return Color.parseColor(hex);
            } catch (IllegalArgumentException bad) {
                return 0;
            }
        }
        return 0;
    }

    /** Map an M3 color role name onto the theme (render.rs color_role). */
    private static int colorRole(FolaTheme.Spec theme, String name) {
        if (name == null || name.trim().isEmpty()) {
            return 0;
        }
        String key = name.trim().toUpperCase();
        if ("PRIMARY".equals(key)) {
            return theme.primary;
        }
        if ("ON_PRIMARY".equals(key)) {
            return theme.onPrimary;
        }
        if ("PRIMARY_CONTAINER".equals(key)) {
            return theme.primaryContainer;
        }
        if ("ON_PRIMARY_CONTAINER".equals(key)) {
            return theme.onPrimaryContainer;
        }
        if ("ON_SECONDARY_CONTAINER".equals(key)) {
            return theme.onSecondaryContainer;
        }
        if ("SECONDARY_CONTAINER".equals(key)) {
            return theme.secondaryContainer;
        }
        if ("ON_TERTIARY_CONTAINER".equals(key)) {
            return theme.onTertiaryContainer;
        }
        if ("TERTIARY_CONTAINER".equals(key)) {
            return theme.tertiaryContainer;
        }
        if ("ERROR".equals(key)) {
            return theme.error;
        }
        if ("ON_ERROR".equals(key)) {
            return theme.onErrorContainer;
        }
        if ("ERROR_CONTAINER".equals(key)) {
            return theme.errorContainer;
        }
        if ("ON_ERROR_CONTAINER".equals(key)) {
            return theme.onErrorContainer;
        }
        if ("SURFACE".equals(key)) {
            return theme.background;
        }
        if ("ON_SURFACE".equals(key)) {
            return theme.onBackground;
        }
        if ("ON_SURFACE_VARIANT".equals(key)) {
            return theme.onSurfaceVariant;
        }
        if ("SURFACE_CONTAINER".equals(key)) {
            return theme.surface;
        }
        if ("SURFACE_CONTAINER_LOW".equals(key)) {
            return theme.surfaceLow;
        }
        if ("SURFACE_CONTAINER_HIGH".equals(key)) {
            return theme.surfaceHigh;
        }
        if ("SURFACE_CONTAINER_HIGHEST".equals(key)) {
            return theme.surfaceHighest;
        }
        if ("OUTLINE".equals(key)) {
            return theme.onSurfaceFaint;
        }
        if ("OUTLINE_VARIANT".equals(key)) {
            return theme.outlineVariant;
        }
        if ("SCRIM".equals(key)) {
            return theme.scrim;
        }
        return 0;
    }

    /** A text node's TextView on the M3 type scale (m3_type). */
    private TextView textView(Activity activity, Node node, FolaTheme.Spec theme) {
        int sizeSp = 14;
        boolean bold = false;
        String role = node.role == null ? "" : node.role.trim();
        if ("DisplayLarge".equals(role)) {
            sizeSp = 57;
            bold = true;
        } else if ("DisplayMedium".equals(role)) {
            sizeSp = 45;
            bold = true;
        } else if ("DisplaySmall".equals(role)) {
            sizeSp = 36;
            bold = true;
        } else if ("HeadlineLarge".equals(role)) {
            sizeSp = 32;
            bold = true;
        } else if ("HeadlineMedium".equals(role)) {
            sizeSp = 28;
            bold = true;
        } else if ("HeadlineSmall".equals(role)) {
            sizeSp = 24;
            bold = true;
        } else if ("TitleLarge".equals(role)) {
            sizeSp = 22;
            bold = true;
        } else if ("TitleMedium".equals(role)) {
            sizeSp = 16;
            bold = true;
        } else if ("TitleSmall".equals(role)) {
            sizeSp = 14;
            bold = true;
        } else if ("BodyLarge".equals(role)) {
            sizeSp = 16;
        } else if ("BodyMedium".equals(role)) {
            sizeSp = 14;
        } else if ("BodySmall".equals(role)) {
            sizeSp = 12;
        } else if ("LabelLarge".equals(role)) {
            sizeSp = 14;
            bold = true;
        } else if ("LabelMedium".equals(role)) {
            sizeSp = 12;
            bold = true;
        } else if ("LabelSmall".equals(role)) {
            sizeSp = 11;
            bold = true;
        }
        float textSizeOverride = numberF(node.textSize);
        if (!Float.isNaN(textSizeOverride)) {
            sizeSp = (int) textSizeOverride;
        }
        String weight = node.weight == null ? "" : node.weight.trim();
        if ("medium".equals(weight) || "semibold".equals(weight) || "bold".equals(weight)) {
            bold = true;
        }
        int color = colorRole(theme, node.on);
        if (color == 0 && node.onHex != null && !node.onHex.trim().isEmpty()) {
            try {
                String hex = node.onHex.trim();
                if (!hex.startsWith("#")) {
                    hex = "#" + hex;
                }
                color = Color.parseColor(hex);
            } catch (IllegalArgumentException bad) {
                color = theme.onBackground;
            }
        }
        if (color == 0) {
            color = theme.onBackground;
        }
        TextView text = Ui.text(activity, node.text, sizeSp, color, bold);
        float lineHeight = numberF(node.lineHeight);
        if (!Float.isNaN(lineHeight)) {
            text.setLineSpacing(Ui.dp(activity, (int) lineHeight) - text.getLineHeight(), 1f);
        } else {
            text.setLineSpacing(Ui.dp(activity, 2), 1f);
        }
        return text;
    }

    /** An icon node's ImageView (role_icon: Material Symbol name → drawable). */
    private ImageView iconView(Activity activity, Node node, FolaTheme.Spec theme) {
        ImageView icon = new ImageView(activity);
        int res = iconResource(node.icon);
        if (res != 0) {
            icon.setImageResource(res);
        }
        int tint = colorRole(theme, node.on);
        if (tint == 0) {
            tint = theme.onSurfaceVariant;
        }
        icon.setColorFilter(tint);
        return icon;
    }

    /** R.drawable.ic_<symbol> lookup (cached reflection over the R class). */
    private static final Map<String, Integer> ICON_CACHE =
            new HashMap<String, Integer>();

    private static int iconResource(String symbol) {
        if (symbol == null || symbol.trim().isEmpty()) {
            return 0;
        }
        String key = symbol.trim();
        if (ICON_CACHE.containsKey(key)) {
            Integer cached = ICON_CACHE.get(key);
            return cached == null ? 0 : cached;
        }
        String field = "ic_" + key;
        int value = 0;
        try {
            Field found = R.drawable.class.getField(field);
            value = found.getInt(null);
        } catch (Throwable missing) {
            value = 0;
        }
        ICON_CACHE.put(key, value);
        return value;
    }

    // ------------------------------------------------------------ motion

    /** Bind a node's view to its transition channel. */
    private void registerTransition(View view, Node node) {
        if (node.transition == null || node.transition.isEmpty()) {
            return;
        }
        Transition spec = transitionSpecs.get(node.transition);
        if (spec == null) {
            return;
        }
        List<View> views = transitionViews.get(spec.id);
        if (views == null) {
            views = new ArrayList<View>();
            transitionViews.put(spec.id, views);
        }
        views.add(view);
        applyTransition(activity, view, spec,
                channels.containsKey(spec.id) ? channels.get(spec.id) : 0f);
    }

    /** Apply a host-driven transition at {@code t} (render.rs apply_transition). */
    private static void applyTransition(Activity activity, View view,
                                        Transition spec, float t) {
        if (spec.opacity != null) {
            view.setAlpha(lerp(spec.opacity[0], spec.opacity[1], t));
        }
        if (spec.offsetX != null) {
            view.setTranslationX(Ui.dp(activity,
                    (int) lerp(spec.offsetX[0], spec.offsetX[1], t)));
        }
        if (spec.offsetY != null) {
            view.setTranslationY(Ui.dp(activity,
                    (int) lerp(spec.offsetY[0], spec.offsetY[1], t)));
        }
        // radius / width / height transitions need layout round-trips the
        // host re-renders on Android — alpha + offsets carry the morphs
        // the launcher's screens declare (splash.exit, login.morph).
    }

    private static float lerp(float from, float to, float t) {
        return from + (to - from) * t;
    }

    /**
     * Run a node's self-timed entrance (render.rs animate): opacity +
     * offsets on the view animator with the token's bezier + delay.
     */
    private void runAnimate(Activity activity, View view, Node node) {
        if (node.animate == null || node.animate.isEmpty()) {
            return;
        }
        Animate spec = animateSpecs.get(node.animate);
        if (spec == null) {
            return;
        }
        Token token = token(spec.token);
        Interpolator easing = bezier(token.bezier);

        if (Motion.seen) {
            // Harness: the end state applies immediately (already-settled
            // snapshots — the shim's animator applies values on set).
            if (spec.opacity != null) {
                view.setAlpha(spec.opacity[1]);
            }
            if (spec.offsetX != null) {
                view.setTranslationX(Ui.dp(activity, (int) spec.offsetX[1]));
            }
            if (spec.offsetY != null) {
                view.setTranslationY(Ui.dp(activity, (int) spec.offsetY[1]));
            }
            return;
        }

        // start state (desktop px → dp)
        if (spec.opacity != null) {
            view.setAlpha(spec.opacity[0]);
        }
        if (spec.offsetX != null) {
            view.setTranslationX(Ui.dp(activity, (int) spec.offsetX[0]));
        }
        if (spec.offsetY != null) {
            view.setTranslationY(Ui.dp(activity, (int) spec.offsetY[0]));
        }
        final View target = view;
        final Animate animation = spec;
        final Interpolator curve = easing;
        final long duration = token.durationMs;
        final long delay = spec.delayMs;
        view.post(new Runnable() {
            @Override
            public void run() {
                android.view.ViewPropertyAnimator animator = target.animate();
                if (animation.opacity != null) {
                    animator.alpha(animation.opacity[1]);
                }
                if (animation.offsetX != null) {
                    animator.translationX(Ui.dp(activity, (int) animation.offsetX[1]));
                }
                if (animation.offsetY != null) {
                    animator.translationY(Ui.dp(activity, (int) animation.offsetY[1]));
                }
                animator.setDuration(duration)
                        .setStartDelay(delay)
                        .setInterpolator(curve)
                        .start();
            }
        });
    }

    /** Resolve a token by name with the desktop's fallback rule. */
    private Token token(String name) {
        Token found = tokens.get(name);
        if (found != null) {
            return found;
        }
        return tokens.get("expressive_default_spatial");
    }

    /**
     * The CSS cubic-bezier sampler (motion.rs cubic_bezier) as an
     * Android interpolator. The expressive curves overshoot — that's
     * the bounce.
     */
    private static Interpolator bezier(float[] points) {
        if (points == null || points.length < 4) {
            return Motion.EXPRESSIVE_SPATIAL;
        }
        try {
            return new PathInterpolator(
                    points[0], points[1], points[2], points[3]);
        } catch (Throwable noPath) {
            return Motion.EXPRESSIVE_SPATIAL;
        }
    }
}
