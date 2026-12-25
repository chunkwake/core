package dev.chunkwake.bridge;

import java.util.LinkedHashMap;
import java.util.Map;

/** Поля верхнего уровня SNBT ответа диалога (его пишет ядро, ключи в кавычках). */
final class Snbt {
    private Snbt() {}

    static Map<String, String> fields(String snbt) {
        var out = new LinkedHashMap<String, String>();
        if (snbt.length() < 2 || snbt.charAt(0) != '{') {
            return out;
        }
        int depth = 0;
        boolean quoted = false;
        int start = 1;
        for (int i = 1; i < snbt.length(); i++) {
            char c = snbt.charAt(i);
            if (quoted) {
                if (c == '\\') {
                    i++;
                } else if (c == '"') {
                    quoted = false;
                }
            } else if (c == '"') {
                quoted = true;
            } else if (c == '{' || c == '[') {
                depth++;
            } else if ((c == '}' || c == ']') && depth > 0) {
                depth--;
            } else if (depth == 0 && (c == ',' || c == '}')) {
                String field = snbt.substring(start, i);
                int end = close(field);
                if (end > 0 && end + 1 < field.length()) {
                    out.put(text(field.substring(0, end + 1)), field.substring(end + 2));
                }
                start = i + 1;
            }
        }
        return out;
    }

    /** Конец строки в кавычках, с которой начинается {@code s}. */
    private static int close(String s) {
        for (int i = 1; i < s.length(); i++) {
            if (s.charAt(i) == '\\') {
                i++;
            } else if (s.charAt(i) == '"') {
                return i;
            }
        }
        return -1;
    }

    /** Значение строки в кавычках; не строка — {@code null}. */
    static String text(String value) {
        if (value == null || value.length() < 2 || value.charAt(0) != '"') {
            return null;
        }
        var out = new StringBuilder();
        for (int i = 1; i < value.length() - 1; i++) {
            char c = value.charAt(i);
            if (c == '\\' && i + 1 < value.length() - 1) {
                char next = value.charAt(++i);
                c = next == 'n' ? '\n' : next;
            }
            out.append(c);
        }
        return out.toString();
    }

    static Float number(String value) {
        if (value == null || value.isEmpty() || value.charAt(0) == '"') {
            return null;
        }
        String digits = "bsLfd".indexOf(value.charAt(value.length() - 1)) >= 0
                ? value.substring(0, value.length() - 1) : value;
        try {
            return Float.valueOf(digits);
        } catch (NumberFormatException e) {
            return null;
        }
    }
}
