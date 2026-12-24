package dev.chunkwake.bridge;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.Image;
import java.awt.image.BufferedImage;
import java.util.Arrays;
import org.bukkit.map.MapCanvas;
import org.bukkit.map.MapCursorCollection;
import org.bukkit.map.MapFont;
import org.bukkit.map.MapPalette;
import org.bukkit.map.MapView;

/** Холст одного рисовальщика ({@code CraftMapCanvas}): −1 — пиксель не тронут. */
@SuppressWarnings({"deprecation", "removal"})
final class MapCanvasImpl implements MapCanvas {
    final byte[] buffer = new byte[128 * 128];
    private final MapViewImpl view;
    private byte[] base = new byte[128 * 128];
    private MapCursorCollection cursors = new MapCursorCollection();

    MapCanvasImpl(MapViewImpl view) {
        this.view = view;
        Arrays.fill(buffer, (byte) -1);
    }

    void base(byte[] base) {
        this.base = base;
    }

    private static boolean inside(int x, int y) {
        return x >= 0 && y >= 0 && x < 128 && y < 128;
    }

    @Override public MapView getMapView() { return view; }
    @Override public MapCursorCollection getCursors() { return cursors; }
    @Override public void setCursors(MapCursorCollection cursors) { this.cursors = cursors; }

    @Override public void setPixelColor(int x, int y, Color color) {
        setPixel(x, y, color == null ? -1 : MapPalette.matchColor(color));
    }

    @Override public Color getPixelColor(int x, int y) {
        byte pixel = getPixel(x, y);
        return pixel == -1 ? null : MapPalette.getColor(pixel);
    }

    @Override public Color getBasePixelColor(int x, int y) {
        return MapPalette.getColor(getBasePixel(x, y));
    }

    @Override public void setPixel(int x, int y, byte color) {
        if (inside(x, y) && buffer[y * 128 + x] != color) {
            buffer[y * 128 + x] = color;
            view.dirty(x, y);
        }
    }

    @Override public byte getPixel(int x, int y) { return inside(x, y) ? buffer[y * 128 + x] : 0; }
    @Override public byte getBasePixel(int x, int y) { return inside(x, y) ? base[y * 128 + x] : 0; }

    @Override public void drawImage(int x, int y, Image image) {
        int fromX = Math.max(-x, 0);
        int fromY = Math.max(-y, 0);
        int toX = Math.max(x, 0);
        int toY = Math.max(y, 0);
        int width = Math.min(image.getWidth(null) - fromX, 128 - toX);
        int height = Math.min(image.getHeight(null) - fromY, 128 - toY);
        if (width <= 0 || height <= 0) {
            return;
        }
        BufferedImage part = new BufferedImage(width, height, BufferedImage.TYPE_INT_ARGB);
        Graphics2D graphics = part.createGraphics();
        graphics.drawImage(image, -fromX, -fromY, null);
        graphics.dispose();
        byte[] bytes = MapPalette.imageToBytes(part);
        for (int row = 0; row < height; row++) {
            for (int col = 0; col < width; col++) {
                setPixel(toX + col, toY + row, bytes[row * width + col]);
            }
        }
    }

    @Override public void drawText(int x, int y, MapFont font, String text) {
        int start = x;
        byte color = MapPalette.DARK_GRAY;
        if (!font.isValid(text)) {
            throw new IllegalArgumentException("text (" + text + ") contains invalid characters");
        }
        for (int i = 0; i < text.length(); i++) {
            char ch = text.charAt(i);
            if (ch == '\n') {
                x = start;
                y += font.getHeight() + 1;
                continue;
            }
            if (ch == '\u00A7') {
                int end = text.indexOf(';', i);
                if (end < 0) {
                    throw new IllegalArgumentException("text (" + text + ") unterminated color string");
                }
                try {
                    color = Byte.parseByte(text.substring(i + 1, end));
                    i = end;
                    continue;
                } catch (NumberFormatException notColor) {
                    // Paper рисует такой знак как обычный.
                }
            }
            MapFont.CharacterSprite sprite = font.getChar(text.charAt(i));
            for (int r = 0; r < font.getHeight(); r++) {
                for (int c = 0; c < sprite.getWidth(); c++) {
                    if (sprite.get(r, c)) {
                        setPixel(x + c, y + r, color);
                    }
                }
            }
            x += sprite.getWidth() + 1;
        }
    }
}
