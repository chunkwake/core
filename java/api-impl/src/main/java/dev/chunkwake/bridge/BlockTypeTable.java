package dev.chunkwake.bridge;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import org.bukkit.Instrument;

/**
 * Свойства {@code BlockType} из ресурса {@code chunkwake/block-types.txt}
 * (генератор — {@code java/tools/blockdata/GenBlockTypes.java}).
 */
record BlockTypeTable(boolean interactable, boolean gravity, int ignite, float friction, Instrument instrument) {
    private static final BlockTypeTable FOREIGN = new BlockTypeTable(false, false, 0, 0.6f, Instrument.PIANO);

    private static final class Holder {
        static final Map<String, BlockTypeTable> ALL = load();
    }

    /** Блок по имени без {@code minecraft:}; у чужого — умолчания ванили. */
    static BlockTypeTable of(String block) { return Holder.ALL.getOrDefault(block, FOREIGN); }

    private static Map<String, BlockTypeTable> load() {
        Map<String, BlockTypeTable> out = new HashMap<>(2048);
        try (var in = new BufferedReader(new InputStreamReader(
                BlockTypeTable.class.getResourceAsStream("/chunkwake/block-types.txt"), StandardCharsets.UTF_8))) {
            for (String line; (line = in.readLine()) != null; ) {
                String[] f = line.split(" ");
                int flags = Integer.parseInt(f[1]);
                out.put(f[0], new BlockTypeTable((flags & 1) != 0, (flags & 2) != 0, Integer.parseInt(f[2]),
                        Float.parseFloat(f[3]), instrument(f[4])));
            }
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
        return out;
    }

    private static Instrument instrument(String name) {
        return switch (name) {
            case "harp" -> Instrument.PIANO;
            case "basedrum" -> Instrument.BASS_DRUM;
            case "snare" -> Instrument.SNARE_DRUM;
            case "hat" -> Instrument.STICKS;
            case "bass" -> Instrument.BASS_GUITAR;
            default -> Instrument.valueOf(name.toUpperCase(java.util.Locale.ROOT));
        };
    }
}
