package org.apache.commons.lang;

/** Совместимость: старый commons-lang 2.x (ItemJoin); работу делает lang3. */
@SuppressWarnings("deprecation")
public final class WordUtils {
    private WordUtils() {
    }

    public static String capitalize(String text) {
        return org.apache.commons.lang3.text.WordUtils.capitalize(text);
    }

    public static String capitalize(String text, char[] delimiters) {
        return org.apache.commons.lang3.text.WordUtils.capitalize(text, delimiters);
    }

    public static String capitalizeFully(String text) {
        return org.apache.commons.lang3.text.WordUtils.capitalizeFully(text);
    }

    public static String capitalizeFully(String text, char[] delimiters) {
        return org.apache.commons.lang3.text.WordUtils.capitalizeFully(text, delimiters);
    }

    public static String uncapitalize(String text) {
        return org.apache.commons.lang3.text.WordUtils.uncapitalize(text);
    }

    public static String swapCase(String text) {
        return org.apache.commons.lang3.text.WordUtils.swapCase(text);
    }

    public static String initials(String text) {
        return org.apache.commons.lang3.text.WordUtils.initials(text);
    }

    public static String wrap(String text, int width) {
        return org.apache.commons.lang3.text.WordUtils.wrap(text, width);
    }

    public static String wrap(String text, int width, String separator, boolean longWords) {
        return org.apache.commons.lang3.text.WordUtils.wrap(text, width, separator, longWords);
    }
}
