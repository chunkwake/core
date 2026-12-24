package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.bossbar.BossBar;
import net.kyori.adventure.bossbar.BossBarImplementation;
import net.kyori.adventure.bossbar.BossBarViewer;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;

/**
 * Полосы босса у клиентов ({@code ServerBossEvent}): кто какую видит и что ей
 * послать. Ими пользуются полосы Bukkit ({@link BossBarImpl}) и Adventure.
 */
final class BossBars {
    /** Что нарисовано на полосе; цвет и деление — порядковые номера, общие для обоих API. */
    interface Look {
        Component name();
        float progress();
        int color();
        int overlay();
        /** Биты {@code ClientboundBossEventPacket}: небо, музыка, туман. */
        int flags();
    }

    /** Зрители одной полосы. */
    static final class Channel {
        final UUID id = UUID.randomUUID();
        private final Look look;
        private final Set<UUID> viewers = ConcurrentHashMap.newKeySet();

        Channel(Look look) { this.look = look; }

        boolean show(UUID player) {
            if (!join(player)) {
                return false;
            }
            sendAdd(player);
            return true;
        }

        /** Зритель скрытой полосы: увидит её, когда она покажется. */
        boolean join(UUID player) {
            if (!viewers.add(player)) {
                return false;
            }
            SHOWN.computeIfAbsent(player, k -> ConcurrentHashMap.newKeySet()).add(this);
            return true;
        }

        void sendAdd(UUID player) {
            send(player, "add " + look.progress() + " " + look.color() + " " + look.overlay() + " "
                    + look.flags() + " " + json(look.name()));
        }

        boolean hide(UUID player) {
            if (!forget(player)) {
                return false;
            }
            Set<Channel> shown = SHOWN.get(player);
            if (shown != null) {
                shown.remove(this);
            }
            sendRemove(player);
            return true;
        }

        void sendRemove(UUID player) { send(player, "remove"); }

        boolean forget(UUID player) { return viewers.remove(player); }

        Set<UUID> viewers() { return viewers; }

        void all(String update) { viewers.forEach(p -> send(p, update)); }

        void progressChanged() { all("progress " + look.progress()); }
        void nameChanged() { all("name " + json(look.name())); }
        void styleChanged() { all("style " + look.color() + " " + look.overlay()); }
        void flagsChanged() { all("flags " + look.flags()); }

        private void send(UUID player, String update) {
            Bridge.world("ent " + player + " boss " + id + " " + update);
        }
    }

    private static final Map<UUID, Set<Channel>> SHOWN = new ConcurrentHashMap<>();

    /** Полосы Adventure по самому объекту: у каждой не больше одного моста. */
    private static final Map<BossBar, Adventure> BARS = new java.util.WeakHashMap<>();

    private BossBars() {}

    private static String json(Component name) {
        return GsonComponentSerializer.gson().serialize(name).replace('\n', ' ');
    }

    /** Игрок вышел: его полосы больше никому не шлём. */
    static void quit(UUID player) {
        Set<Channel> shown = SHOWN.remove(player);
        if (shown != null) {
            for (Channel c : shown) {
                c.forget(player);
                if (c.look instanceof Adventure a) {
                    a.release();
                }
            }
        }
    }

    static void show(UUID player, BossBar bar) {
        Adventure a;
        synchronized (BARS) {
            a = BARS.computeIfAbsent(bar, Adventure::new);
        }
        a.listen();
        a.channel.show(player);
    }

    static void hide(UUID player, BossBar bar) {
        Adventure a;
        synchronized (BARS) {
            a = BARS.get(bar);
        }
        if (a != null) {
            a.channel.hide(player);
            a.release();
        }
    }

    /** {@code Player.activeBossBars}: только полосы Adventure, как у Paper. */
    static Iterable<BossBar> of(UUID player) {
        List<BossBar> out = new ArrayList<>();
        for (Channel c : SHOWN.getOrDefault(player, Set.of())) {
            if (c.look instanceof Adventure a && a.bar.get() != null) {
                out.add(a.bar.get());
            }
        }
        return out;
    }

    /** {@code BossBarImplementationImpl}: слушает правки полосы, пока у неё есть зрители. */
    static final class Adventure implements BossBar.Listener, Look, BossBarImplementation {
        /** Слабая: сама полоса — ключ {@code WeakHashMap}. */
        private final java.lang.ref.WeakReference<BossBar> bar;
        private final Channel channel = new Channel(this);
        /** Держит полосу живой, пока её видят. */
        private BossBar shown;

        Adventure(BossBar bar) { this.bar = new java.lang.ref.WeakReference<>(bar); }

        synchronized void listen() {
            if (shown == null) {
                shown = bar.get();
                if (shown != null) {
                    shown.addListener(this);
                }
            }
        }

        synchronized void release() {
            if (shown != null && channel.viewers.isEmpty()) {
                shown.removeListener(this);
                shown = null;
            }
        }

        private BossBar now() { return shown != null ? shown : bar.get(); }

        public Component name() { return now().name(); }
        public float progress() { return now().progress(); }
        public int color() { return now().color().ordinal(); }
        public int overlay() { return now().overlay().ordinal(); }
        public int flags() {
            int bits = 0;
            for (BossBar.Flag f : now().flags()) {
                bits |= 1 << f.ordinal();
            }
            return bits;
        }

        @Override public void bossBarNameChanged(BossBar b, Component was, Component now) { channel.nameChanged(); }
        @Override public void bossBarProgressChanged(BossBar b, float was, float now) { channel.progressChanged(); }
        @Override public void bossBarColorChanged(BossBar b, BossBar.Color was, BossBar.Color now) {
            channel.styleChanged();
        }
        @Override public void bossBarOverlayChanged(BossBar b, BossBar.Overlay was, BossBar.Overlay now) {
            channel.styleChanged();
        }
        @Override public void bossBarFlagsChanged(BossBar b, Set<BossBar.Flag> added, Set<BossBar.Flag> removed) {
            channel.flagsChanged();
        }

        @Override
        public Iterable<? extends BossBarViewer> viewers() {
            List<BossBarViewer> out = new ArrayList<>();
            for (UUID id : channel.viewers) {
                if (org.bukkit.Bukkit.getPlayer(id) instanceof BossBarViewer v) {
                    out.add(v);
                }
            }
            return out;
        }
    }

    /** Служба Adventure: {@code BossBar.viewers()}. */
    public static final class Provider implements BossBarImplementation.Provider {
        @Override
        public BossBarImplementation create(BossBar bar) {
            synchronized (BARS) {
                return BARS.computeIfAbsent(bar, Adventure::new);
            }
        }
    }
}
