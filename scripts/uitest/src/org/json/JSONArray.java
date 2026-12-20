package org.json;

import java.util.ArrayList;
import java.util.List;

/** Harness shim: the JSONArray subset the launcher UI parses. */
public class JSONArray {

    final List<Object> values = new ArrayList<Object>();

    public JSONArray() {
    }

    public JSONArray(String json) {
        if (json != null && json.trim().startsWith("[")) {
            values.addAll(JSONObject.parseArray(json.trim()).values);
        }
    }

    public int length() {
        return values.size();
    }

    public JSONObject getJSONObject(int index) {
        return optJSONObject(index);
    }

    public JSONObject optJSONObject(int index) {
        Object value = index >= 0 && index < values.size() ? values.get(index) : null;
        return value instanceof JSONObject ? (JSONObject) value : null;
    }

    public String optString(int index) {
        Object value = index >= 0 && index < values.size() ? values.get(index) : null;
        return value == null ? "" : String.valueOf(value);
    }

    public String optString(int index, String fallback) {
        Object value = index >= 0 && index < values.size() ? values.get(index) : null;
        return value == null || value == JSONObject.NULL ? fallback
                : String.valueOf(value);
    }

    public Object opt(int index) {
        return index >= 0 && index < values.size() ? values.get(index) : null;
    }

    public JSONArray put(Object value) {
        values.add(value);
        return this;
    }

    public String toString() {
        StringBuilder out = new StringBuilder("[");
        for (int i = 0; i < values.size(); i++) {
            if (i > 0) {
                out.append(',');
            }
            out.append(JSONObject.writeValue(values.get(i)));
        }
        out.append(']');
        return out.toString();
    }
}
