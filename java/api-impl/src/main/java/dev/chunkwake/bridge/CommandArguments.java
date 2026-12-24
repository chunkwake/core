package dev.chunkwake.bridge;

import com.google.common.collect.Range;
import com.mojang.brigadier.LiteralMessage;
import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.exceptions.SimpleCommandExceptionType;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.argument.AxisSet;
import io.papermc.paper.command.brigadier.argument.SignedMessageResolver;
import io.papermc.paper.command.brigadier.argument.position.ColumnBlockPosition;
import io.papermc.paper.command.brigadier.argument.position.ColumnFinePosition;
import io.papermc.paper.command.brigadier.argument.predicate.BlockInWorldPredicate;
import io.papermc.paper.command.brigadier.argument.predicate.ItemStackPredicate;
import io.papermc.paper.command.brigadier.argument.range.DoubleRangeProvider;
import io.papermc.paper.command.brigadier.argument.range.IntegerRangeProvider;
import io.papermc.paper.command.brigadier.argument.resolvers.AngleResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.BlockPositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.ColumnBlockPositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.ColumnFinePositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.FinePositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.PlayerProfileListResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.RotationResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.EntitySelectorArgumentResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.PlayerSelectorArgumentResolver;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.math.Position;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import java.util.ArrayList;
import java.util.Collection;
import java.util.EnumSet;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.function.Function;
import java.util.stream.Stream;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.Style;
import net.kyori.adventure.text.format.TextColor;
import org.bukkit.Axis;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.HeightMap;
import org.bukkit.Keyed;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.World;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;
import org.bukkit.util.Vector;

/**
 * Типы аргументов Paper {@code ArgumentTypes.*}: разбор и подсказки ванильных
 * {@code net.minecraft.commands.arguments.*} поверх Bukkit API.
 *
 * <p>Команды плагинов целиком разбирает их Brigadier-дерево в JVM, поэтому
 * важны разбор строки, подсказки и значение, которое получит обработчик.
 */
public final class CommandArguments {
    private CommandArguments() {}

    @FunctionalInterface
    private interface Parser<T> {
        T parse(StringReader reader) throws CommandSyntaxException;
    }

    private record Arg<T>(Parser<T> parser, java.util.function.Supplier<Stream<String>> options, List<String> examples)
            implements ArgumentType<T> {
        @Override public T parse(StringReader reader) throws CommandSyntaxException {
            return parser.parse(reader);
        }

        /** {@code SharedSuggestionProvider.suggest(Resource)}: без {@code minecraft:} тоже подходит. */
        @Override public <S> CompletableFuture<Suggestions> listSuggestions(CommandContext<S> context,
                SuggestionsBuilder builder) {
            String typed = builder.getRemainingLowerCase();
            options.get().forEach(option -> {
                String low = option.toLowerCase(Locale.ROOT);
                if (low.startsWith(typed) || low.startsWith("minecraft:" + typed)) {
                    builder.suggest(option);
                }
            });
            return builder.buildFuture();
        }

        @Override public Collection<String> getExamples() {
            return examples;
        }
    }

    private static <T> ArgumentType<T> of(Parser<T> parser, java.util.function.Supplier<Stream<String>> options,
            String... examples) {
        return new Arg<>(parser, options, List.of(examples));
    }

    private static <T> ArgumentType<T> of(Parser<T> parser, String... examples) {
        return of(parser, Stream::empty, examples);
    }

    private static CommandSyntaxException error(StringReader reader, String text) {
        SimpleCommandExceptionType type = new SimpleCommandExceptionType(new LiteralMessage(text));
        return reader == null ? type.create() : type.createWithContext(reader);
    }

    // ---------------------------------------------------------------- токены

    /** Токен до пробела; пробелы внутри {@code []}, {@code {}} и кавычек не считаются. */
    private static String readToken(StringReader reader) throws CommandSyntaxException {
        int start = reader.getCursor();
        int depth = 0;
        char quote = 0;
        while (reader.canRead()) {
            char c = reader.peek();
            if (quote != 0) {
                if (c == '\\' && reader.canRead(2)) {
                    reader.skip();
                } else if (c == quote) {
                    quote = 0;
                }
            } else if (depth > 0 && (c == '"' || c == '\'')) {
                quote = c;
            } else if (c == '[' || c == '{') {
                depth++;
            } else if ((c == ']' || c == '}') && depth > 0) {
                depth--;
            } else if (Character.isWhitespace(c) && depth == 0) {
                break;
            }
            reader.skip();
        }
        if (reader.getCursor() == start) {
            throw CommandSyntaxException.BUILT_IN_EXCEPTIONS.dispatcherUnknownArgument()
                    .createWithContext(reader);
        }
        return reader.getString().substring(start, reader.getCursor());
    }

    private static String rest(StringReader reader) {
        String text = reader.getRemaining();
        reader.setCursor(reader.getTotalLength());
        return text;
    }

    /** {@code IdentifierArgument}. */
    private static NamespacedKey readKey(StringReader reader) throws CommandSyntaxException {
        int start = reader.getCursor();
        while (reader.canRead() && (Character.isLetterOrDigit(reader.peek())
                || "_:/.-".indexOf(reader.peek()) >= 0)) {
            reader.skip();
        }
        NamespacedKey key = NamespacedKey.fromString(reader.getString().substring(start, reader.getCursor()));
        if (key == null || reader.getCursor() == start) {
            reader.setCursor(start);
            throw error(reader, "Invalid ID");
        }
        return key;
    }

    private static <E extends Enum<E>> ArgumentType<E> constant(Class<E> type, Function<E, String> name, String what) {
        List<String> names = Stream.of(type.getEnumConstants()).map(name).toList();
        return of(reader -> {
            int start = reader.getCursor();
            String word = reader.readUnquotedString();
            for (E value : type.getEnumConstants()) {
                if (name.apply(value).equals(word)) {
                    return value;
                }
            }
            reader.setCursor(start);
            throw error(reader, "Unknown " + what + ": " + word);
        }, names::stream, names.get(0));
    }

    // ---------------------------------------------------------------- селекторы

    private static Stream<String> selectors(boolean entities) {
        return Stream.concat(Bukkit.getOnlinePlayers().stream().map(Player::getName),
                entities ? Stream.of("@a", "@e", "@n", "@p", "@r", "@s") : Stream.of("@a", "@p", "@r", "@s"));
    }

    private static List<Entity> select(String token, CommandSourceStack source) throws CommandSyntaxException {
        if (!token.startsWith("@")) {
            Player player = Bukkit.getPlayerExact(token);
            if (player != null) {
                return List.of(player);
            }
            try {
                Entity entity = Bukkit.getEntity(UUID.fromString(token));
                return entity == null ? List.of() : List.of(entity);
            } catch (IllegalArgumentException notUuid) {
                return List.of();
            }
        }
        try {
            Entity executor = source.getExecutor();
            return Bukkit.selectEntities(executor != null ? executor : source.getSender(), token);
        } catch (IllegalArgumentException wrong) {
            throw error(null, "Invalid selector: " + token);
        }
    }

    private static String selector(StringReader reader, boolean single, boolean players)
            throws CommandSyntaxException {
        int start = reader.getCursor();
        String token = readToken(reader);
        if (!token.startsWith("@")) {
            return token;
        }
        char kind = token.length() < 2 ? ' ' : token.charAt(1);
        if ("aenprs".indexOf(kind) < 0) {
            reader.setCursor(start);
            throw error(reader, "Unknown selector type '" + token + "'");
        }
        boolean many = (kind == 'a' || kind == 'e') && !token.contains("limit=1,") && !token.contains("limit=1]");
        if (single && many) {
            reader.setCursor(start);
            throw error(reader, players ? "Only one player is allowed, but the provided selector allows more than one"
                    : "Only one entity is allowed, but the provided selector allows more than one");
        }
        if (players && (kind == 'e' || kind == 'n') && !token.contains("type=player")
                && !token.contains("type=minecraft:player")) {
            reader.setCursor(start);
            throw error(reader, "Only players may be affected by this command, but the provided selector includes "
                    + "entities");
        }
        return token;
    }

    private static List<Player> players(String token, CommandSourceStack source) throws CommandSyntaxException {
        List<Player> out = new ArrayList<>();
        for (Entity e : select(token, source)) {
            if (e instanceof Player p) {
                out.add(p);
            }
        }
        return out;
    }

    public static ArgumentType<PlayerSelectorArgumentResolver> player() {
        return of(reader -> {
            String token = selector(reader, true, true);
            return source -> {
                List<Player> found = players(token, source);
                if (found.isEmpty()) {
                    throw error(null, "No player was found");
                }
                return List.of(found.get(0));
            };
        }, () -> selectors(false), "Player", "0123", "@e", "dd12be42-52a9-4a91-a8a1-11c01849e498");
    }

    public static ArgumentType<PlayerSelectorArgumentResolver> players() {
        return of(reader -> {
            String token = selector(reader, false, true);
            return source -> {
                List<Player> found = players(token, source);
                // `EntitySelector.findPlayers`: пустой селектор — не ошибка, неизвестное имя — ошибка.
                if (found.isEmpty() && !token.startsWith("@")) {
                    throw error(null, "No player was found");
                }
                return found;
            };
        }, () -> selectors(false), "Player", "0123", "@a");
    }

    public static ArgumentType<EntitySelectorArgumentResolver> entity() {
        return of(reader -> {
            String token = selector(reader, true, false);
            return source -> {
                List<Entity> found = select(token, source);
                if (found.isEmpty()) {
                    throw error(null, "No entity was found");
                }
                return List.of(found.get(0));
            };
        }, () -> selectors(true), "Player", "0123", "@e[limit=1]");
    }

    public static ArgumentType<EntitySelectorArgumentResolver> entities() {
        return of(reader -> {
            String token = selector(reader, false, false);
            return source -> select(token, source);
        }, () -> selectors(true), "Player", "0123", "@e", "@e[type=foo]");
    }

    /** {@code GameProfileArgument}: селектор игроков или имя, в том числе не в сети. */
    public static ArgumentType<PlayerProfileListResolver> playerProfiles() {
        return of(reader -> {
            String token = selector(reader, false, true);
            return source -> {
                List<com.destroystokyo.paper.profile.PlayerProfile> out = new ArrayList<>();
                for (Player p : players(token, source)) {
                    out.add(p.getPlayerProfile());
                }
                if (out.isEmpty()) {
                    if (token.startsWith("@")) {
                        throw error(null, "No player was found");
                    }
                    out.add(Bukkit.createProfile(token));
                }
                return out;
            };
        }, () -> selectors(false), "Player", "0123", "@a");
    }

    // ---------------------------------------------------------------- координаты

    /** Одна координата: число, {@code ~сдвиг} или {@code ^сдвиг}. */
    private record Coord(char kind, double value) {
        static Coord read(StringReader reader, boolean whole, boolean center) throws CommandSyntaxException {
            if (!reader.canRead()) {
                throw error(reader, "Incomplete (expected coordinates)");
            }
            char kind = reader.peek();
            if (kind == '~' || kind == '^') {
                reader.skip();
                boolean number = reader.canRead() && !Character.isWhitespace(reader.peek());
                return new Coord(kind, number ? reader.readDouble() : 0);
            }
            int start = reader.getCursor();
            if (whole) {
                return new Coord(' ', reader.readInt());
            }
            double value = reader.readDouble();
            boolean fraction = reader.getString().substring(start, reader.getCursor()).contains(".");
            return new Coord(' ', center && !fraction ? value + 0.5 : value);
        }

        double get(double base) {
            return kind == '~' ? base + value : value;
        }
    }

    private static Coord[] coords(StringReader reader, int count, boolean whole, boolean center)
            throws CommandSyntaxException {
        int start = reader.getCursor();
        Coord[] out = new Coord[count];
        for (int i = 0; i < count; i++) {
            if (i > 0) {
                if (!reader.canRead() || reader.peek() != ' ') {
                    reader.setCursor(start);
                    throw error(reader, "Incomplete (expected " + count + " coordinates)");
                }
                reader.skip();
            }
            out[i] = Coord.read(reader, whole, center && (count == 2 || i != 1));
        }
        long local = Stream.of(out).filter(c -> c.kind == '^').count();
        if (local != 0 && local != count) {
            reader.setCursor(start);
            throw error(reader, "Cannot mix world & local coordinates (everything must either use ^ or not)");
        }
        return out;
    }

    /** {@code WorldCoordinates} и {@code LocalCoordinates}. */
    private static Vector resolve(Coord[] c, CommandSourceStack source) {
        Location at = source.getLocation();
        if (c[0].kind == '^') {
            Vector forward = at.getDirection();
            Location upwards = at.clone();
            upwards.setPitch(at.getPitch() - 90);
            Vector up = upwards.getDirection();
            Vector left = forward.clone().crossProduct(up).multiply(-1);
            return at.toVector().add(left.multiply(c[0].value)).add(up.multiply(c[1].value))
                    .add(forward.multiply(c.length > 2 ? c[2].value : 0));
        }
        return c.length == 2 ? new Vector(c[0].get(at.getX()), at.getY(), c[1].get(at.getZ()))
                : new Vector(c[0].get(at.getX()), c[1].get(at.getY()), c[2].get(at.getZ()));
    }

    public static ArgumentType<BlockPositionResolver> blockPosition() {
        return of(reader -> {
            Coord[] c = coords(reader, 3, true, false);
            return source -> {
                Vector v = resolve(c, source);
                return Position.block(v.getBlockX(), v.getBlockY(), v.getBlockZ());
            };
        }, () -> Stream.of("~", "~ ~", "~ ~ ~"), "0 0 0", "~ ~ ~", "^ ^ ^", "^1 ^ ^-5", "~0.5 ~1 ~-5");
    }

    private record BlockColumn(int blockX, int blockZ) implements ColumnBlockPosition {
    }

    private record FineColumn(double x, double z) implements ColumnFinePosition {
    }

    public static ArgumentType<ColumnBlockPositionResolver> columnBlockPosition() {
        return of(reader -> {
            Coord[] c = coords(reader, 2, true, false);
            return source -> {
                Vector v = resolve(c, source);
                return new BlockColumn(v.getBlockX(), v.getBlockZ());
            };
        }, () -> Stream.of("~", "~ ~"), "0 0", "~ ~", "~1 ~-2", "^ ^");
    }

    public static ArgumentType<FinePositionResolver> finePosition(boolean centerIntegers) {
        return of(reader -> {
            Coord[] c = coords(reader, 3, false, centerIntegers);
            return source -> {
                Vector v = resolve(c, source);
                return Position.fine(v.getX(), v.getY(), v.getZ());
            };
        }, () -> Stream.of("~", "~ ~", "~ ~ ~"), "0 0 0", "~ ~ ~", "^ ^ ^", "0.1 -0.5 .9");
    }

    public static ArgumentType<ColumnFinePositionResolver> columnFinePosition(boolean centerIntegers) {
        return of(reader -> {
            Coord[] c = coords(reader, 2, false, centerIntegers);
            return source -> {
                Vector v = resolve(c, source);
                return new FineColumn(v.getX(), v.getZ());
            };
        }, () -> Stream.of("~", "~ ~"), "0 0", "~ ~", "0.1 -0.5");
    }

    /** {@code RotationArgument}: сначала поворот, потом наклон. */
    public static ArgumentType<RotationResolver> rotation() {
        return of(reader -> {
            Coord[] c = coords(reader, 2, false, false);
            return source -> {
                boolean relative = c[0].kind == '~' || c[1].kind == '~';
                Location at = relative ? source.getLocation() : null;
                return io.papermc.paper.math.Rotation.rotation((float) c[0].get(at == null ? 0 : at.getYaw()),
                        (float) c[1].get(at == null ? 0 : at.getPitch()));
            };
        }, "0 0", "~ ~", "~-5 ~5");
    }

    public static ArgumentType<AngleResolver> angle() {
        return of(reader -> {
            Coord c = Coord.read(reader, false, false);
            return source -> Location.normalizeYaw((float) c.get(c.kind == '~' ? source.getLocation().getYaw() : 0));
        }, "0", "~", "~-5");
    }

    private static final class Axes extends com.google.common.collect.ForwardingSet<Axis> implements AxisSet {
        private final EnumSet<Axis> inner = EnumSet.noneOf(Axis.class);

        @Override protected java.util.Set<Axis> delegate() {
            return inner;
        }
    }

    public static ArgumentType<AxisSet> axes() {
        return of(reader -> {
            Axes out = new Axes();
            while (reader.canRead() && !Character.isWhitespace(reader.peek())) {
                char c = reader.read();
                if ("xyz".indexOf(c) < 0 || !out.add(Axis.valueOf(String.valueOf(c).toUpperCase(Locale.ROOT)))) {
                    throw error(reader, "Invalid swizzle, expected combination of 'x', 'y' and 'z'");
                }
            }
            return out;
        }, "xyz", "x");
    }

    // ---------------------------------------------------------------- блоки и предметы

    private static Stream<String> keys(RegistryKey<? extends Keyed> registry) {
        return RegistryAccess.registryAccess().getRegistry(registry).keyStream().map(NamespacedKey::toString);
    }

    /** {@code блок[свойства]{nbt}}: NBT отдельной строкой ({@code null} — нет). */
    private static String[] block(StringReader reader) throws CommandSyntaxException {
        String token = readToken(reader);
        int nbt = token.indexOf('{');
        return nbt < 0 ? new String[] {token, null} : new String[] {token.substring(0, nbt), token.substring(nbt)};
    }

    public static ArgumentType<BlockState> blockState() {
        return of(reader -> {
            int start = reader.getCursor();
            String[] parts = block(reader);
            try {
                return Bukkit.createBlockData(parts[0]).createBlockState();
            } catch (IllegalArgumentException wrong) {
                reader.setCursor(start);
                throw error(reader, "Unknown block type '" + parts[0] + "'");
            }
        }, () -> keys(RegistryKey.BLOCK), "stone", "minecraft:stone", "stone[foo=bar]", "foo{bar=baz}");
    }

    /** Условие на блок: {@code камень[свойство=значение]} или {@code #тег}. */
    public static java.util.function.Predicate<BlockData> blockPredicate(StringReader reader)
            throws CommandSyntaxException {
        int start = reader.getCursor();
        String[] parts = block(reader);
        try {
            return parts[0].startsWith("#") ? taggedBlock(parts[0]) : untagged(parts[0]);
        } catch (IllegalArgumentException wrong) {
            reader.setCursor(start);
            throw error(reader, "Unknown block type '" + parts[0] + "'");
        }
    }

    public static ArgumentType<BlockInWorldPredicate> blockInWorldPredicate() {
        return of(reader -> {
            java.util.function.Predicate<BlockData> test = blockPredicate(reader);
            return (block, loadChunk) -> {
                if (!loadChunk && !block.getWorld().isChunkLoaded(block.getX() >> 4, block.getZ() >> 4)) {
                    return BlockInWorldPredicate.Result.UNLOADED_CHUNK;
                }
                return test.test(block.getBlockData()) ? BlockInWorldPredicate.Result.TRUE
                        : BlockInWorldPredicate.Result.FALSE;
            };
        }, () -> keys(RegistryKey.BLOCK), "stone", "minecraft:stone", "stone[foo=bar]", "#stone");
    }

    private static java.util.function.Predicate<BlockData> untagged(String text) {
        BlockData wanted = Bukkit.createBlockData(text);
        return data -> data.matches(wanted);
    }

    /** {@code #тег[свойство=значение]}: у блока тега должны быть и свойства. */
    private static java.util.function.Predicate<BlockData> taggedBlock(String text) {
        int open = text.indexOf('[');
        String name = open < 0 ? text.substring(1) : text.substring(1, open);
        NamespacedKey key = NamespacedKey.fromString(name);
        org.bukkit.Tag<org.bukkit.Material> tag = key == null ? null
                : Bukkit.getTag(org.bukkit.Tag.REGISTRY_BLOCKS, key, org.bukkit.Material.class);
        if (tag == null) {
            throw new IllegalArgumentException(name);
        }
        List<String> wanted = open < 0 ? List.of()
                : List.of(text.substring(open + 1, text.length() - 1).replace(" ", "").split(","));
        return data -> {
            String state = data.getAsString().replace('[', ',').replace(']', ',');
            return tag.isTagged(data.getMaterial())
                    && wanted.stream().allMatch(w -> w.isEmpty() || state.contains("," + w + ","));
        };
    }

    public static ArgumentType<ItemStack> itemStack() {
        return of(reader -> {
            int start = reader.getCursor();
            String token = readToken(reader);
            try {
                return Bukkit.getItemFactory().createItemStack(token);
            } catch (IllegalArgumentException wrong) {
                reader.setCursor(start);
                throw error(reader, "Unknown item '" + token + "'");
            }
        }, () -> keys(RegistryKey.ITEM), "stick", "minecraft:stick", "stick{foo=bar}");
    }

    /** {@code ItemPredicateArgument}: предмет, {@code #тег} или {@code *} и условия на компоненты. */
    public static ArgumentType<ItemStackPredicate> itemStackPredicate() {
        return of(reader -> {
            int start = reader.getCursor();
            String token = readToken(reader);
            int open = token.indexOf('[');
            String type = open < 0 ? token : token.substring(0, open);
            java.util.function.Predicate<ItemStack> kind;
            NamespacedKey key = NamespacedKey.fromString(type.startsWith("#") ? type.substring(1) : type);
            if (type.equals("*")) {
                kind = stack -> true;
            } else if (type.startsWith("#")) {
                org.bukkit.Tag<org.bukkit.Material> tag = key == null ? null
                        : Bukkit.getTag(org.bukkit.Tag.REGISTRY_ITEMS, key, org.bukkit.Material.class);
                if (tag == null) {
                    reader.setCursor(start);
                    throw error(reader, "Unknown item tag '" + type.substring(1) + "'");
                }
                kind = stack -> tag.isTagged(stack.getType());
            } else {
                org.bukkit.Material material = key == null ? null : org.bukkit.Material.matchMaterial(key.toString());
                if (material == null || !material.isItem()) {
                    reader.setCursor(start);
                    throw error(reader, "Unknown item '" + type + "'");
                }
                kind = stack -> stack.getType() == material;
            }
            var components = open < 0 ? null : ItemPredicates.parse(token.substring(open + 1, token.length() - 1));
            if (open >= 0 && components == null) {
                reader.setCursor(start + open);
                throw error(reader, "Malformed item predicate");
            }
            return stack -> kind.test(stack) && (components == null || components.test(stack));
        }, () -> Stream.concat(Stream.of("*"), keys(RegistryKey.ITEM)), "stick", "minecraft:stick", "#stick",
                "*[damage=5]");
    }

    // ---------------------------------------------------------------- текст

    public static ArgumentType<NamedTextColor> namedColor() {
        return of(reader -> {
            String name = reader.readUnquotedString();
            NamedTextColor color = NamedTextColor.NAMES.value(name);
            if (color == null) {
                throw error(reader, "Unknown color '" + name + "'");
            }
            return color;
        }, () -> NamedTextColor.NAMES.keys().stream(), "red", "green");
    }

    public static ArgumentType<TextColor> hexColor() {
        return of(reader -> {
            String text = reader.readUnquotedString();
            TextColor color = text.length() != 3 && text.length() != 6 ? null : TextColor.fromCSSHexString("#" + text);
            if (color == null) {
                throw error(reader, "Invalid hex color code '" + text + "'");
            }
            return color;
        }, "F00", "FF0000");
    }

    private static net.minecraft.nbt.Tag snbt(StringReader reader, String what) throws CommandSyntaxException {
        int start = reader.getCursor();
        char first = reader.canRead() ? reader.peek() : ' ';
        if (first == '"' || first == '\'') {
            return net.minecraft.nbt.StringTag.valueOf(reader.readQuotedString());
        }
        String token = readToken(reader);
        try {
            return ItemWire.value(token);
        } catch (RuntimeException wrong) {
            reader.setCursor(start);
            throw error(reader, "Invalid " + what + ": " + token);
        }
    }

    public static ArgumentType<Component> component() {
        return of(reader -> {
            net.minecraft.nbt.Tag tag = snbt(reader, "chat component");
            return ItemNbtCodec.tagToComponent(tag);
        }, "\"hello world\"", "'hello world'", "{text:\"hello world\"}", "[\"\"]");
    }

    public static ArgumentType<Style> style() {
        return of(reader -> {
            net.minecraft.nbt.Tag tag = snbt(reader, "style");
            if (!(tag instanceof net.minecraft.nbt.CompoundTag c)) {
                throw error(reader, "Invalid style: " + tag);
            }
            net.minecraft.nbt.CompoundTag text = c.copy();
            text.putString("text", "");
            return ItemNbtCodec.tagToComponent(text).style();
        }, "{bold: true}", "{color: 'red'}", "{}");
    }

    private record Message(String content) implements SignedMessageResolver {
        /** Подпись цепочки сюда не доходит: сообщение без подписи, как у консоли в Paper. */
        @Override public CompletableFuture<SignedMessage> resolveSignedMessage(String name,
                CommandContext<CommandSourceStack> context) {
            return CompletableFuture.completedFuture(SignedMessage.system(content, Component.text(content)));
        }
    }

    public static ArgumentType<SignedMessageResolver> signedMessage() {
        return of(reader -> new Message(rest(reader)), "Hello world!", "foo", "@e", "Hello @p :)");
    }

    // ---------------------------------------------------------------- ключи и числа

    public static ArgumentType<NamespacedKey> namespacedKey() {
        return of(CommandArguments::readKey, "foo", "foo:bar", "012");
    }

    public static ArgumentType<Key> key() {
        return of(CommandArguments::readKey, "foo", "foo:bar", "012");
    }

    private static String[] range(StringReader reader) throws CommandSyntaxException {
        int start = reader.getCursor();
        while (reader.canRead() && (Character.isDigit(reader.peek()) || ".-".indexOf(reader.peek()) >= 0)) {
            reader.skip();
        }
        String text = reader.getString().substring(start, reader.getCursor());
        int dots = text.indexOf("..");
        String min = dots < 0 ? text : text.substring(0, dots);
        String max = dots < 0 ? text : text.substring(dots + 2);
        if (min.isEmpty() && max.isEmpty()) {
            reader.setCursor(start);
            throw error(reader, "Expected value or range of values");
        }
        return new String[] {min, max};
    }

    private static <C extends Comparable<C>> Range<C> range(StringReader reader, Function<String, C> number)
            throws CommandSyntaxException {
        int start = reader.getCursor();
        String[] ends = range(reader);
        try {
            C min = ends[0].isEmpty() ? null : number.apply(ends[0]);
            C max = ends[1].isEmpty() ? null : number.apply(ends[1]);
            if (min != null && max != null && min.compareTo(max) > 0) {
                reader.setCursor(start);
                throw error(reader, "Min cannot be bigger than max");
            }
            return min == null ? Range.atMost(max) : max == null ? Range.atLeast(min) : Range.closed(min, max);
        } catch (NumberFormatException wrong) {
            reader.setCursor(start);
            throw error(reader, "Invalid number '" + ends[0] + ".." + ends[1] + "'");
        }
    }

    public static ArgumentType<IntegerRangeProvider> integerRange() {
        return of(reader -> {
            Range<Integer> range = range(reader, Integer::valueOf);
            return () -> range;
        }, "0..5", "0", "-5", "-100..", "..100");
    }

    public static ArgumentType<DoubleRangeProvider> doubleRange() {
        return of(reader -> {
            Range<Double> range = range(reader, Double::valueOf);
            return () -> range;
        }, "0..5.2", "0", "-5.4", "-100.76..", "..100");
    }

    /** {@code TimeArgument}: тики или число с {@code d}, {@code s}, {@code t}. */
    public static ArgumentType<Integer> time(int minTicks) {
        return of(reader -> {
            float value = reader.readFloat();
            String unit = reader.readUnquotedString();
            int factor = switch (unit) {
                case "d" -> 24000;
                case "s" -> 20;
                case "t", "" -> 1;
                default -> throw error(reader, "Invalid unit");
            };
            int ticks = Math.round(value * factor);
            if (ticks < minTicks) {
                throw error(reader, "The tick count must not be less than " + minTicks + ", found " + ticks);
            }
            return ticks;
        }, "0d", "0s", "0t", "0");
    }

    // ---------------------------------------------------------------- прочее

    public static ArgumentType<DisplaySlot> scoreboardDisplaySlot() {
        return constant(DisplaySlot.class, DisplaySlot::getId, "display slot");
    }

    public static ArgumentType<World> world() {
        return of(reader -> {
            int start = reader.getCursor();
            NamespacedKey key = readKey(reader);
            World world = Bukkit.getWorld(key);
            if (world == null) {
                reader.setCursor(start);
                throw error(reader, "Unknown dimension '" + key + "'");
            }
            return world;
        }, () -> Bukkit.getWorlds().stream().map(w -> w.getKey().toString()), "minecraft:overworld",
                "minecraft:the_nether");
    }

    public static ArgumentType<GameMode> gameMode() {
        return constant(GameMode.class, m -> m.name().toLowerCase(Locale.ROOT), "game mode");
    }

    public static ArgumentType<HeightMap> heightMap() {
        // `Heightmap.Types.keepAfterWorldgen`: карты генерации командам не нужны.
        ArgumentType<HeightMap> all = constant(HeightMap.class, m -> m.name().toLowerCase(Locale.ROOT), "heightmap");
        List<String> names = Stream.of(HeightMap.values()).map(m -> m.name().toLowerCase(Locale.ROOT))
                .filter(n -> !n.endsWith("_wg")).toList();
        return of(all::parse, names::stream, names.get(0));
    }

    public static ArgumentType<UUID> uuid() {
        return of(reader -> {
            int start = reader.getCursor();
            String token = readToken(reader);
            try {
                return UUID.fromString(token);
            } catch (IllegalArgumentException wrong) {
                reader.setCursor(start);
                throw error(reader, "Invalid UUID");
            }
        }, "dd12be42-52a9-4a91-a8a1-11c01849e498");
    }

    public static ArgumentType<Criteria> objectiveCriteria() {
        return of(reader -> Bukkit.getScoreboardCriteria(readToken(reader)),
                () -> Stream.of("dummy", "trigger", "deathCount", "playerKillCount", "totalKillCount", "health", "food",
                        "air", "armor", "xp", "level"), "foo", "foo.bar.baz", "minecraft:foo");
    }

    public static ArgumentType<LookAnchor> entityAnchor() {
        return constant(LookAnchor.class, a -> a.name().toLowerCase(Locale.ROOT), "entity anchor position");
    }

    public static ArgumentType<Mirror> templateMirror() {
        return constant(Mirror.class, m -> m.name().toLowerCase(Locale.ROOT), "mirror");
    }

    public static ArgumentType<StructureRotation> templateRotation() {
        // `Rotation`: в ваниле `clockwise_180` называется `180`.
        return constant(StructureRotation.class, r -> r == StructureRotation.CLOCKWISE_180 ? "180"
                : r == StructureRotation.COUNTERCLOCKWISE_90 ? "counterclockwise_90"
                : r.name().toLowerCase(Locale.ROOT), "rotation");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public static <T> ArgumentType<TypedKey<T>> resourceKey(RegistryKey<T> registryKey) {
        return of(reader -> TypedKey.create(registryKey, readKey(reader)), () -> keys((RegistryKey) registryKey),
                "foo", "foo:bar", "012");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public static <T> ArgumentType<T> resource(RegistryKey<T> registryKey) {
        return of(reader -> {
            int start = reader.getCursor();
            NamespacedKey key = readKey(reader);
            Registry registry = RegistryAccess.registryAccess().getRegistry((RegistryKey) registryKey);
            T value = (T) registry.get(key);
            if (value == null) {
                reader.setCursor(start);
                throw error(reader, "Can't find element '" + key + "' of type '" + registryKey.key() + "'");
            }
            return value;
        }, () -> keys((RegistryKey) registryKey), "foo", "foo:bar", "012");
    }
}
