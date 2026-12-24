package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.EnumSet;
import java.util.List;
import java.util.Set;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarFlag;
import org.bukkit.boss.BarStyle;
import org.bukkit.boss.BossBar;
import org.bukkit.entity.Player;

/** {@code CraftBossBar}: полоса Bukkit, каждая правка сразу уходит зрителям. */
class BossBarImpl implements BossBar, BossBars.Look {
    private final BossBars.Channel channel = new BossBars.Channel(this);
    private final Set<BarFlag> flags = EnumSet.noneOf(BarFlag.class);
    private String title;
    private BarColor color;
    private BarStyle style;
    private double progress = 1.0D;
    private boolean visible = true;

    BossBarImpl(String title, BarColor color, BarStyle style, BarFlag[] flags) {
        this.title = title == null ? "" : title;
        this.color = color == null ? BarColor.WHITE : color;
        this.style = style == null ? BarStyle.SOLID : style;
        if (flags != null) {
            this.flags.addAll(List.of(flags));
        }
    }

    public Component name() { return ChunkwakeServer.legacy(title); }
    public float progress() { return (float) progress; }
    public int color() { return color.ordinal(); }
    public int overlay() { return style.ordinal(); }
    public int flags() {
        int bits = 0;
        synchronized (flags) {
            for (BarFlag f : flags) {
                // Порядок битов пакета: небо, музыка, туман — как в `BarFlag`.
                bits |= 1 << f.ordinal();
            }
        }
        return bits;
    }

    @Override public String getTitle() { return title; }
    @Override public void setTitle(String title) {
        this.title = title == null ? "" : title;
        if (visible) channel.nameChanged();
    }
    @Override public BarColor getColor() { return color; }
    @Override public void setColor(BarColor color) {
        this.color = java.util.Objects.requireNonNull(color, "color");
        if (visible) channel.styleChanged();
    }
    @Override public BarStyle getStyle() { return style; }
    @Override public void setStyle(BarStyle style) {
        this.style = java.util.Objects.requireNonNull(style, "style");
        if (visible) channel.styleChanged();
    }
    @Override public void addFlag(BarFlag flag) {
        synchronized (flags) {
            if (!flags.add(flag)) return;
        }
        if (visible) channel.flagsChanged();
    }
    @Override public void removeFlag(BarFlag flag) {
        synchronized (flags) {
            if (!flags.remove(flag)) return;
        }
        if (visible) channel.flagsChanged();
    }
    @Override public boolean hasFlag(BarFlag flag) {
        synchronized (flags) {
            return flags.contains(flag);
        }
    }

    @Override public double getProgress() { return progress; }
    @Override public void setProgress(double progress) {
        if (!(progress >= 0.0D && progress <= 1.0D)) {
            throw new IllegalArgumentException("Progress must be between 0.0 and 1.0 (" + progress + ")");
        }
        this.progress = progress;
        if (visible) channel.progressChanged();
    }

    @Override public void addPlayer(Player player) {
        if (player == null) {
            throw new IllegalArgumentException("player == null");
        }
        if (!player.isOnline()) {
            return;
        }
        if (visible) {
            channel.show(player.getUniqueId());
        } else {
            channel.join(player.getUniqueId());
        }
    }
    @Override public void removePlayer(Player player) {
        if (player == null) {
            throw new IllegalArgumentException("player == null");
        }
        channel.hide(player.getUniqueId());
    }
    @Override public void removeAll() { List.copyOf(channel.viewers()).forEach(channel::hide); }
    @Override public List<Player> getPlayers() {
        List<Player> out = new ArrayList<>();
        for (UUID id : channel.viewers()) {
            Player p = Bukkit.getPlayer(id);
            if (p != null) {
                out.add(p);
            }
        }
        return List.copyOf(out);
    }

    @Override public void setVisible(boolean visible) {
        if (this.visible == visible) {
            return;
        }
        this.visible = visible;
        channel.viewers().forEach(visible ? channel::sendAdd : channel::sendRemove);
    }
    @Override public boolean isVisible() { return visible; }
    @Override public void show() { setVisible(true); }
    @Override public void hide() { setVisible(false); }
}
