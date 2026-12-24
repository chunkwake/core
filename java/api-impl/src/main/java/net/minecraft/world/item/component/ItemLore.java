package net.minecraft.world.item.component;

import com.mojang.serialization.Codec;
import java.util.List;
import net.minecraft.network.chat.Component;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code ItemLore}. */
public class ItemLore {
    public static final ItemLore EMPTY = new ItemLore(List.of());
    public static final int MAX_LINES = 256;
    public static final Codec<ItemLore> CODEC = net.minecraft.util.ExtraCodecs.unit(EMPTY);
    public static final StreamCodec<ItemLore> STREAM_CODEC = StreamCodec.unit(EMPTY);

    private final List<Component> lines;
    private final List<Component> styledLines;

    public ItemLore(List<Component> lines) {
        this(lines, lines == null ? List.of() : List.copyOf(lines));
    }

    public ItemLore(List<Component> lines, List<Component> styledLines) {
        this.lines = lines == null ? List.of() : List.copyOf(lines);
        this.styledLines = styledLines == null ? this.lines : List.copyOf(styledLines);
    }

    /** {@code ItemLore.styledLines()} (CraftEngine ItemLoreProxy). */
    public List<Component> styledLines() {
        return this.styledLines;
    }

    /** {@code ItemLore.lines()}. */
    public List<Component> lines() {
        return this.lines;
    }

    /** {@code ItemLore.getStyleLines()} (старое имя в CraftEngine). */
    public List<Component> getStyleLines() {
        return this.styledLines;
    }

    public ItemLore withLineAdded(Component line) {
        java.util.List<Component> next = new java.util.ArrayList<>(this.lines);
        next.add(line);
        return new ItemLore(next);
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof ItemLore that
                && java.util.Objects.equals(this.lines, that.lines)
                && java.util.Objects.equals(this.styledLines, that.styledLines);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.lines, this.styledLines);
    }
}
