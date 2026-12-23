package org.json;

import java.util.LinkedHashMap;
import java.util.Map;

/** Harness shim: the JSONObject subset the launcher UI parses. */
public class JSONObject {


    final Map<String, Object> map = new LinkedHashMap<String, Object>();

    public JSONObject() {
    }

    public JSONObject(String json) {
        if (json != null) {
            parse(json.trim());
        }
    }

    public int length() {
        return map.size();
    }

    public boolean has(String key) {
        return map.containsKey(key);
    }

    public boolean isNull(String key) {
        return map.get(key) == null;
    }

    public Object get(String key) {
        Object value = map.get(key);
        if (value == null) {
            throw new RuntimeException("JSONObject[" + key + "] not found.");
        }
        return value;
    }

    public Object opt(String key) {
        return map.get(key);
    }

    public String optString(String key, String fallback) {
        Object value = map.get(key);
        if (value == null) {
            return fallback;
        }
        if (value == JSONObject.NULL) {
            return fallback;
        }
        return String.valueOf(value);
    }

    public String optString(String key) {
        Object value = map.get(key);
        return value == null ? "" : String.valueOf(value);
    }

    public int optInt(String key, int fallback) {
        Object value = map.get(key);
        if (value instanceof Number) {
            return ((Number) value).intValue();
        }
        try {
            return value == null ? fallback : (int) Double.parseDouble(
                    String.valueOf(value));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    public int optInt(String key) {
        return optInt(key, 0);
    }

    public long optLong(String key, long fallback) {
        Object value = map.get(key);
        if (value instanceof Number) {
            return ((Number) value).longValue();
        }
        try {
            return value == null ? fallback : (long) Double.parseDouble(
                    String.valueOf(value));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    public long optLong(String key) {
        return optLong(key, 0);
    }

    public double optDouble(String key, double fallback) {
        Object value = map.get(key);
        if (value instanceof Number) {
            return ((Number) value).doubleValue();
        }
        try {
            return value == null ? fallback : Double.parseDouble(String.valueOf(value));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    public boolean optBoolean(String key, boolean fallback) {
        Object value = map.get(key);
        if (value instanceof Boolean) {
            return (Boolean) value;
        }
        if (value instanceof String) {
            return Boolean.parseBoolean((String) value);
        }
        return fallback;
    }

    public boolean optBoolean(String key) {
        return optBoolean(key, false);
    }

    public JSONObject optJSONObject(String key) {
        Object value = map.get(key);
        return value instanceof JSONObject ? (JSONObject) value : null;
    }

    public JSONArray optJSONArray(String key) {
        Object value = map.get(key);
        return value instanceof JSONArray ? (JSONArray) value : null;
    }

    public java.util.Iterator<String> keys() {
        return map.keySet().iterator();
    }

    public java.util.Set<String> keySet() {
        return map.keySet();
    }

    public JSONObject put(String key, Object value) {
        map.put(key, value);
        return this;
    }

    public JSONObject put(String key, boolean value) {
        return put(key, (Object) Boolean.valueOf(value));
    }

    public JSONObject put(String key, int value) {
        return put(key, (Object) Integer.valueOf(value));
    }

    public JSONObject put(String key, long value) {
        return put(key, (Object) Long.valueOf(value));
    }

    public JSONObject put(String key, double value) {
        return put(key, (Object) Double.valueOf(value));
    }

    public JSONObject putOpt(String key, Object value) {
        if (key != null && value != null) {
            map.put(key, value);
        }
        return this;
    }

    public JSONObject accumulate(String key, Object value) {
        Object existing = map.get(key);
        if (existing instanceof JSONArray) {
            ((JSONArray) existing).put(value);
        } else {
            JSONArray array = new JSONArray();
            array.put(existing);
            array.put(value);
            map.put(key, array);
        }
        return this;
    }

    public Object remove(String key) {
        return map.remove(key);
    }

    public String toString() {
        StringBuilder out = new StringBuilder("{");
        boolean first = true;
        for (Map.Entry<String, Object> entry : map.entrySet()) {
            if (!first) {
                out.append(',');
            }
            first = false;
            out.append(quote(entry.getKey())).append(':')
                    .append(writeValue(entry.getValue()));
        }
        out.append('}');
        return out.toString();
    }

    public static final Object NULL = new Object() {
        public String toString() {
            return "null";
        }
    };

    static String writeValue(Object value) {
        StringBuilder out = new StringBuilder();
        if (value == null || value == NULL) {
            out.append("null");
        } else if (value instanceof String) {
            out.append(quote((String) value));
        } else if (value instanceof JSONObject) {
            out.append(value.toString());
        } else if (value instanceof JSONArray) {
            out.append(value.toString());
        } else {
            out.append(value);
        }
        return out.toString();
    }

    public static String quote(String raw) {
        StringBuilder out = new StringBuilder("\"");
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            switch (c) {
                case '"':
                    out.append("\\\"");
                    break;
                case '\\':
                    out.append("\\\\");
                    break;
                case '\n':
                    out.append("\\n");
                    break;
                case '\r':
                    out.append("\\r");
                    break;
                case '\t':
                    out.append("\\t");
                    break;
                default:
                    out.append(c);
            }
        }
        out.append('"');
        return out.toString();
    }

    // ── the mini parser ────────────────────────────────────────────────

    private void parse(String json) {
        Parser parser = new Parser(json);
        Object value = parser.parseValue();
        if (value instanceof JSONObject) {
            map.putAll(((JSONObject) value).map);
        }
    }

    static JSONArray parseArray(String json) {
        Parser parser = new Parser(json);
        return (JSONArray) parser.parseValue();
    }

    private static final class Parser {
        final String source;
        int pos;

        Parser(String source) {
            this.source = source;
        }

        Object parseValue() {
            skip();
            char c = peek();
            if (c == '{') {
                return parseObject();
            }
            if (c == '[') {
                return parseArray();
            }
            if (c == '"') {
                return parseString();
            }
            if (c == 't') {
                expect("true");
                return Boolean.TRUE;
            }
            if (c == 'f') {
                expect("false");
                return Boolean.FALSE;
            }
            if (c == 'n') {
                expect("null");
                return JSONObject.NULL;
            }
            return parseNumber();
        }

        JSONObject parseObject() {
            JSONObject object = new JSONObject();
            expect("{");
            skip();
            if (peek() == '}') {
                pos++;
                return object;
            }
            while (true) {
                skip();
                String key = parseString();
                skip();
                expect(":");
                Object value = parseValue();
                object.map.put(key, value);
                skip();
                char c = peek();
                if (c == ',') {
                    pos++;
                    continue;
                }
                if (c == '}') {
                    pos++;
                    return object;
                }
                throw new RuntimeException("bad object at " + pos);
            }
        }

        JSONArray parseArray() {
            JSONArray array = new JSONArray();
            expect("[");
            skip();
            if (peek() == ']') {
                pos++;
                return array;
            }
            while (true) {
                Object value = parseValue();
                array.values.add(value);
                skip();
                char c = peek();
                if (c == ',') {
                    pos++;
                    continue;
                }
                if (c == ']') {
                    pos++;
                    return array;
                }
                throw new RuntimeException("bad array at " + pos);
            }
        }

        String parseString() {
            expect("\"");
            StringBuilder out = new StringBuilder();
            while (pos < source.length()) {
                char c = source.charAt(pos++);
                if (c == '"') {
                    return out.toString();
                }
                if (c == '\\') {
                    char escape = source.charAt(pos++);
                    switch (escape) {
                        case 'n':
                            out.append('\n');
                            break;
                        case 't':
                            out.append('\t');
                            break;
                        case 'r':
                            out.append('\r');
                            break;
                        case 'u':
                            out.append((char) Integer.parseInt(
                                    source.substring(pos, pos + 4), 16));
                            pos += 4;
                            break;
                        default:
                            out.append(escape);
                    }
                } else {
                    out.append(c);
                }
            }
            throw new RuntimeException("unterminated string");
        }

        Object parseNumber() {
            int start = pos;
            while (pos < source.length() && "-+.eE0123456789".indexOf(
                    source.charAt(pos)) >= 0) {
                pos++;
            }
            String raw = source.substring(start, pos);
            if (raw.indexOf('.') >= 0 || raw.indexOf('e') >= 0
                    || raw.indexOf('E') >= 0) {
                return Double.parseDouble(raw);
            }
            try {
                return Long.parseLong(raw);
            } catch (NumberFormatException e) {
                return Double.parseDouble(raw);
            }
        }

        void skip() {
            while (pos < source.length()
                    && Character.isWhitespace(source.charAt(pos))) {
                pos++;
            }
        }

        char peek() {
            if (pos >= source.length()) {
                throw new RuntimeException("unexpected end");
            }
            return source.charAt(pos);
        }

        void expect(String token) {
            skip();
            if (!source.startsWith(token, pos)) {
                throw new RuntimeException("expected " + token + " at " + pos
                        + " in " + source.substring(Math.max(0, pos - 10),
                        Math.min(source.length(), pos + 20)));
            }
            pos += token.length();
        }
    }
}
