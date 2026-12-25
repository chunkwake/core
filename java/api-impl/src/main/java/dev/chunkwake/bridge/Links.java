package dev.chunkwake.bridge;

import java.net.URI;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.ServerLinks;

/**
 * {@code ServerLinks} поверх строк пакета: {@code t <номер вида> <url>} или
 * {@code c <url> <JSON компонента>}. Номера видов — порядок {@code Type}.
 */
final class Links implements ServerLinks {
    private static final GsonComponentSerializer GSON = GsonComponentSerializer.gson();

    private final Supplier<String> read;
    private final Consumer<String> write;

    private Links(Supplier<String> read, Consumer<String> write) {
        this.read = read;
        this.write = write;
    }

    /** Своя копия (для {@code PlayerLinksSendEvent} и {@code copy()}). */
    static Links local(String lines) {
        String[] held = {lines};
        return new Links(() -> held[0], next -> held[0] = next);
    }

    /** Ссылки сервера, их видит каждое новое соединение. */
    static Links server() {
        return new Links(() -> Bridge.world("serverlinks get"), next -> Bridge.world("serverlinks set " + next));
    }

    private record Link(Type type, Component name, URI url) implements ServerLink {
        @Override public Type getType() { return type; }
        @Override public Component displayName() { return name; }

        @Override
        public String getDisplayName() {
            return LegacyComponentSerializer.legacySection().serialize(name);
        }

        @Override public URI getUrl() { return url; }

        String line() {
            return type != null ? "t " + type.ordinal() + " " + url : "c " + url + " " + GSON.serialize(name);
        }
    }

    private static Component title(Type type) {
        // Ключи ванильного {@code KnownLinkType}.
        String key = type == Type.REPORT_BUG ? "report_bug" : type.name().toLowerCase(java.util.Locale.ROOT);
        return Component.translatable("known_server_link." + key);
    }

    String lines() {
        return read.get();
    }

    static String lines(List<ServerLink> links) {
        var out = new ArrayList<String>();
        for (ServerLink l : links) {
            out.add(new Link(l.getType(), l.displayName(), l.getUrl()).line());
        }
        return String.join("\n", out);
    }

    @Override
    public List<ServerLink> getLinks() {
        var out = new ArrayList<ServerLink>();
        for (String line : read.get().split("\n")) {
            String[] f = line.split(" ", 3);
            if (f.length < 3) {
                continue;
            }
            if (f[0].equals("t")) {
                Type type = Type.values()[Integer.parseInt(f[1])];
                out.add(new Link(type, title(type), URI.create(f[2])));
            } else {
                out.add(new Link(null, GSON.deserialize(f[2]), URI.create(f[1])));
            }
        }
        return List.copyOf(out);
    }

    @Override
    public ServerLink getLink(Type type) {
        return getLinks().stream().filter(l -> l.getType() == type).findFirst().orElse(null);
    }

    private ServerLink add(Link link) {
        var all = new ArrayList<>(getLinks());
        all.add(link);
        write.accept(lines(all));
        return link;
    }

    @Override
    public ServerLink setLink(Type type, URI url) {
        ServerLink old = getLink(type);
        if (old != null) {
            removeLink(old);
        }
        return addLink(type, url);
    }

    @Override
    public ServerLink addLink(Type type, URI url) {
        return add(new Link(java.util.Objects.requireNonNull(type, "type"), title(type),
                java.util.Objects.requireNonNull(url, "url")));
    }

    @Override
    public ServerLink addLink(Component name, URI url) {
        return add(new Link(null, java.util.Objects.requireNonNull(name, "displayName"),
                java.util.Objects.requireNonNull(url, "url")));
    }

    @Override
    public ServerLink addLink(String name, URI url) {
        return addLink(LegacyComponentSerializer.legacySection().deserialize(name), url);
    }

    @Override
    public boolean removeLink(ServerLink link) {
        var all = new ArrayList<>(getLinks());
        boolean removed = all.remove(link);
        write.accept(lines(all));
        return removed;
    }

    @Override
    public ServerLinks copy() {
        return local(read.get());
    }
}
