package net.minecraft.resources;

import com.mojang.serialization.Codec;
import java.util.Objects;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.network.codec.StreamCodec;

/** Минимальный NMS {@code Identifier} (namespace:path). */
public final class Identifier implements Comparable<Identifier> {
    public static final char NAMESPACE_SEPARATOR = ':';
    public static final String DEFAULT_NAMESPACE = "minecraft";
    public static final String REALMS_NAMESPACE = "realms";
    public static final String ALLOWED_NAMESPACE_CHARACTERS = "0123456789_-.";

    /** {@code Identifier.CODEC} (CraftEngine loot codec). */
    public static final Codec<Identifier> CODEC =
            Codec.STRING.xmap(Identifier::parse, Identifier::toString);
    /** {@code Identifier.STREAM_CODEC} (26.x). */
    public static final StreamCodec<Identifier> STREAM_CODEC =
            ByteBufCodecs.STRING_UTF8.map(Identifier::parse, Identifier::toString);

    private final String namespace;
    private final String path;

    private Identifier(String namespace, String path) {
        this.namespace = namespace;
        this.path = path;
    }

    public static Identifier parse(String value) {
        String input = value == null ? "" : value;
        int colon = input.indexOf(':');
        String namespace = colon < 0 ? DEFAULT_NAMESPACE : input.substring(0, colon);
        String path = colon < 0 ? input : input.substring(colon + 1);
        return new Identifier(namespace.isEmpty() ? DEFAULT_NAMESPACE : namespace, path);
    }

    public static Identifier fromNamespaceAndPath(String namespace, String path) {
        return new Identifier(namespace == null || namespace.isEmpty() ? DEFAULT_NAMESPACE : namespace,
                path == null ? "" : path);
    }

    /** {@code Identifier.withDefaultNamespace(String)} (BlockTags и др.). */
    public static Identifier withDefaultNamespace(String path) {
        return fromNamespaceAndPath(DEFAULT_NAMESPACE, path);
    }

    public static Identifier tryBuild(String namespace, String path) {
        return fromNamespaceAndPath(namespace, path);
    }

    public static Identifier bySeparator(String value, char separator) {
        int index = value.indexOf(separator);
        if (index < 0) {
            return withDefaultNamespace(value);
        }
        return fromNamespaceAndPath(value.substring(0, index), value.substring(index + 1));
    }

    public String getNamespace() { return this.namespace; }
    public String getPath() { return this.path; }

    public Identifier withPath(String path) { return fromNamespaceAndPath(this.namespace, path); }

    public Identifier withPath(java.util.function.UnaryOperator<String> operator) {
        return fromNamespaceAndPath(this.namespace, operator.apply(this.path));
    }

    public Identifier withPrefix(String prefix) {
        return fromNamespaceAndPath(this.namespace, prefix + this.path);
    }

    public Identifier withSuffix(String suffix) {
        return fromNamespaceAndPath(this.namespace, this.path + suffix);
    }

    public String toShortString() { return this.namespace + this.path; }

    public String toDebugFileName() {
        return this.namespace + "_" + this.path;
    }

    public String toLanguageKey() { return this.namespace + "." + this.path; }

    public String toLanguageKey(String type) { return this.toLanguageKey() + "." + type; }

    public String toLanguageKey(String type, String key) { return this.toLanguageKey(type) + "." + key; }

    public String toShortLanguageKey() { return this.path; }

    public java.nio.file.Path resolveAgainst(java.nio.file.Path root) {
        return root.resolve(this.namespace).resolve(this.path);
    }

    public static boolean isAllowedInIdentifier(char c) {
        return (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9')
                || c == '_' || c == '-' || c == '.' || c == '/';
    }

    public static boolean validPathChar(char c) { return isAllowedInIdentifier(c); }

    public static boolean isValidPath(String path) { return path != null && !path.isEmpty(); }

    public static boolean isValidNamespace(String namespace) {
        return namespace != null && !namespace.isEmpty();
    }

    public static Identifier tryParse(String value) {
        try {
            return parse(value);
        } catch (RuntimeException broken) {
            return null;
        }
    }

    @Override public String toString() { return this.namespace + ":" + this.path; }
    @Override public boolean equals(Object other) {
        return other instanceof Identifier i && i.namespace.equals(this.namespace)
                && i.path.equals(this.path);
    }
    @Override public int hashCode() { return Objects.hash(this.namespace, this.path); }
    @Override public int compareTo(Identifier other) {
        int byNamespace = this.namespace.compareTo(other.namespace);
        return byNamespace != 0 ? byNamespace : this.path.compareTo(other.path);
    }
}
