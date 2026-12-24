package org.bukkit.craftbukkit.map;

import java.util.List;
import java.util.function.Supplier;
import org.bukkit.entity.Player;
import org.bukkit.map.MapCanvas;
import org.bukkit.map.MapCursor;
import org.bukkit.map.MapCursorCollection;
import org.bukkit.map.MapRenderer;
import org.bukkit.map.MapView;

/** Обычная карта как рисовальщик: первый в {@link MapView#getRenderers()}, плагины его убирают. */
public class CraftMapRenderer extends MapRenderer {
    private final Supplier<byte[]> colors;
    private final Supplier<List<MapCursor>> decorations;

    public CraftMapRenderer(Supplier<byte[]> colors, Supplier<List<MapCursor>> decorations) {
        super(false);
        this.colors = colors;
        this.decorations = decorations;
    }

    @Override
    @SuppressWarnings("deprecation")
    public void render(MapView map, MapCanvas canvas, Player player) {
        byte[] pixels = colors.get();
        for (int i = 0; i < pixels.length; i++) {
            canvas.setPixel(i & 127, i >> 7, pixels[i]);
        }
        MapCursorCollection cursors = canvas.getCursors();
        while (cursors.size() > 0) {
            cursors.removeCursor(cursors.getCursor(0));
        }
        decorations.get().forEach(cursors::addCursor);
    }
}
