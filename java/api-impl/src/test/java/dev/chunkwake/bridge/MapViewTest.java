package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.awt.image.BufferedImage;
import org.bukkit.map.MinecraftFont;
import org.junit.jupiter.api.Test;

/** Холст карты: выход за край, прозрачные пиксели, картинка с отрицательным сдвигом, текст. */
@SuppressWarnings({"deprecation", "removal"})
class MapViewTest {
    @Test
    void canvasClipsAndDraws() {
        MapCanvasImpl canvas = new MapCanvasImpl(MapViewImpl.blank());
        assertEquals(-1, canvas.getPixel(3, 3));
        canvas.setPixel(-1, 5, (byte) 4);
        canvas.setPixel(128, 5, (byte) 4);
        assertEquals(0, canvas.getPixel(128, 5));
        BufferedImage red = new BufferedImage(200, 4, BufferedImage.TYPE_INT_ARGB);
        for (int x = 0; x < 200; x++) {
            red.setRGB(x, 0, 0xFFFF0000);
            red.setRGB(x, 3, x < 10 ? 0xFFFFFFFF : 0xFFFF0000);
        }
        canvas.drawImage(-10, 1, red);
        byte color = canvas.getPixel(0, 1);
        assertTrue(color >= 4 || color < 0);
        assertEquals(color, canvas.getPixel(127, 1));
        // Белые десять столбцов ушли за левый край.
        assertEquals(color, canvas.getPixel(0, 4));
        // Прозрачное — 0: под ним останется прежний рисовальщик не виден, как в Paper.
        assertEquals(0, canvas.getPixel(0, 2));
        canvas.drawText(2, 20, MinecraftFont.Font, "§16;I");
        boolean drawn = false;
        for (int x = 0; x < 8; x++) {
            drawn |= canvas.getPixel(x, 21) == 16;
        }
        assertTrue(drawn);
    }
}
