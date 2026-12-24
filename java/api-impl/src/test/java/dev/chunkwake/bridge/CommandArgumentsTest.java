package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import org.junit.jupiter.api.Test;

/** {@code VanillaArgumentProvider.player/players/playerProfiles} в Chunkwake. */
final class CommandArgumentsTest {
    @Test
    void parsesSelectorsAndPlayerNames() throws Exception {
        assertNotNull(CommandArguments.player().parse(new StringReader("@a[limit=1]")));
        rejects(CommandArguments.player(), "@a[limit=2]");
        rejects(CommandArguments.players(), "@e");
        assertNotNull(CommandArguments.entities().parse(new StringReader("@e[type=cow, limit=3]")));
        assertNotNull(CommandArguments.players().parse(new StringReader("@p")));
        assertNotNull(CommandArguments.player().parse(new StringReader("Notch")));
        assertNotNull(CommandArguments.playerProfiles().parse(new StringReader("@a")));
        assertNotNull(CommandArguments.playerProfiles().parse(new StringReader("Notch")));
    }

    @Test
    void parsesRotationAndResources() throws Exception {
        var rotation = CommandArguments.rotation().parse(new StringReader("90 -45"));
        var resolved = rotation.resolve(null);
        org.junit.jupiter.api.Assertions.assertEquals(90.0F, resolved.yaw());
        org.junit.jupiter.api.Assertions.assertEquals(-45.0F, resolved.pitch());

    }

    @Test
    void rejectsEmptyInput() {
        assertThrows(CommandSyntaxException.class,
                () -> CommandArguments.player().parse(new StringReader("")));
        assertThrows(CommandSyntaxException.class,
                () -> CommandArguments.playerProfiles().parse(new StringReader("")));
    }

    private static final java.util.List<org.bukkit.Location> AT = java.util.List.of(
            new org.bukkit.Location(null, 10.5, 64, -3.5, 90, 0));

    private static io.papermc.paper.command.brigadier.CommandSourceStack source() {
        return (io.papermc.paper.command.brigadier.CommandSourceStack) java.lang.reflect.Proxy.newProxyInstance(
                CommandArgumentsTest.class.getClassLoader(),
                new Class<?>[] {io.papermc.paper.command.brigadier.CommandSourceStack.class},
                (p, m, a) -> m.getName().equals("getLocation") ? AT.get(0).clone() : null);
    }

    private static <T> T parse(com.mojang.brigadier.arguments.ArgumentType<T> type, String text) throws Exception {
        StringReader reader = new StringReader(text + " tail");
        T out = type.parse(reader);
        org.junit.jupiter.api.Assertions.assertEquals(" tail", reader.getRemaining(), text);
        return out;
    }

    private static void rejects(com.mojang.brigadier.arguments.ArgumentType<?> type, String text) {
        assertThrows(CommandSyntaxException.class, () -> type.parse(new StringReader(text)), text);
    }

    @Test
    void positionsAreAbsoluteRelativeAndLocal() throws Exception {
        var block = CommandArguments.blockPosition();
        assertEquals(io.papermc.paper.math.Position.block(1, 2, -3), parse(block, "1 2 -3").resolve(source()));
        assertEquals(io.papermc.paper.math.Position.block(12, 64, -4), parse(block, "~2 ~ ~").resolve(source()));
        rejects(block, "1.5 2 3");
        rejects(block, "1 2");
        rejects(block, "^ ~ ^");
        // Взгляд на запад (yaw 90): вперёд — −X, влево — +Z.
        var ahead = parse(CommandArguments.finePosition(false), "^1 ^2 ^3").resolve(source());
        assertEquals(7.5, ahead.x(), 1e-6);
        assertEquals(66, ahead.y(), 1e-6);
        assertEquals(-2.5, ahead.z(), 1e-6);
        // `Vec3Argument(centerCorrect)`: целые X и Z — в середину блока.
        var center = parse(CommandArguments.finePosition(true), "1 2 3").resolve(source());
        assertEquals(io.papermc.paper.math.Position.fine(1.5, 2, 3.5), center);
        var column = parse(CommandArguments.columnFinePosition(true), "1 ~1").resolve(source());
        assertEquals(1.5, column.x());
        assertEquals(-2.5, column.z());
        assertEquals(-4, parse(CommandArguments.columnBlockPosition(), "0 ~").resolve(source()).blockZ());
        assertEquals(100f, parse(CommandArguments.angle(), "~10").resolve(source()));
    }

    @Test
    void valuesAndRanges() throws Exception {
        assertEquals(200, parse(CommandArguments.time(0), "10s"));
        assertEquals(12000, parse(CommandArguments.time(0), "0.5d"));
        rejects(CommandArguments.time(5), "3");
        rejects(CommandArguments.time(0), "3x");
        assertEquals(com.google.common.collect.Range.closed(1, 5), parse(CommandArguments.integerRange(), "1..5")
                .range());
        assertEquals(com.google.common.collect.Range.atMost(-2), parse(CommandArguments.integerRange(), "..-2")
                .range());
        assertEquals(com.google.common.collect.Range.atLeast(0.5), parse(CommandArguments.doubleRange(), "0.5..")
                .range());
        assertEquals(com.google.common.collect.Range.closed(3.0, 3.0), parse(CommandArguments.doubleRange(), "3")
                .range());
        rejects(CommandArguments.integerRange(), "5..1");
        rejects(CommandArguments.integerRange(), "..");
        assertEquals(java.util.Set.of(org.bukkit.Axis.X, org.bukkit.Axis.Z), parse(CommandArguments.axes(), "xz"));
        rejects(CommandArguments.axes(), "xx");
        assertEquals("test:a/b", parse(CommandArguments.namespacedKey(), "test:a/b").toString());
        assertEquals("minecraft:a", parse(CommandArguments.key(), "a").asString());
        assertEquals(net.kyori.adventure.text.format.TextColor.color(0xFF0000),
                parse(CommandArguments.hexColor(), "F00"));
        assertEquals(net.kyori.adventure.text.format.NamedTextColor.DARK_RED,
                parse(CommandArguments.namedColor(), "dark_red"));
        rejects(CommandArguments.namedColor(), "crimson");
        assertEquals(org.bukkit.GameMode.CREATIVE, parse(CommandArguments.gameMode(), "creative"));
        assertEquals(org.bukkit.block.structure.StructureRotation.CLOCKWISE_180,
                parse(CommandArguments.templateRotation(), "180"));
        assertEquals(org.bukkit.scoreboard.DisplaySlot.BELOW_NAME,
                parse(CommandArguments.scoreboardDisplaySlot(), "below_name"));
        assertEquals("привет @a", CommandArguments.signedMessage().parse(new StringReader("привет @a"))
                .resolveSignedMessage("m", null).get().message());
    }

    @Test
    void textIsSnbt() throws Exception {
        assertEquals(net.kyori.adventure.text.Component.text("a b",
                net.kyori.adventure.text.format.NamedTextColor.RED),
                parse(CommandArguments.component(), "{text:\"a b\",color:red}"));
        assertEquals(net.kyori.adventure.text.Component.text("a b"),
                parse(CommandArguments.component(), "\"a b\""));
        org.junit.jupiter.api.Assertions.assertTrue(parse(CommandArguments.style(), "{bold:1b}")
                .hasDecoration(net.kyori.adventure.text.format.TextDecoration.BOLD));
    }

    @Test
    void itemPredicatesTestComponents() throws Exception {
        ItemMetaKindsTest.server();
        var pick = new org.bukkit.inventory.ItemStack(org.bukkit.Material.IRON_PICKAXE);
        pick.editMeta(org.bukkit.inventory.meta.Damageable.class, m -> m.setDamage(5));
        var type = CommandArguments.itemStackPredicate();
        for (String yes : java.util.List.of("iron_pickaxe", "*", "*[damage=5]", "*[damage=4|damage=5]",
                "iron_pickaxe[damage,!custom_name]", "*[count=1, max_damage=250]")) {
            org.junit.jupiter.api.Assertions.assertTrue(parse(type, yes).test(pick), yes);
        }
        for (String no : java.util.List.of("stone", "*[damage=4]", "*[custom_name]", "*[!damage]", "*[count=2]")) {
            org.junit.jupiter.api.Assertions.assertFalse(parse(type, no).test(pick), no);
        }
        rejects(type, "nothing_like_this");
        var suggestions = type.listSuggestions(null, new com.mojang.brigadier.suggestion.SuggestionsBuilder(
                "iron_pick", 0)).get();
        assertEquals("minecraft:iron_pickaxe", suggestions.getList().get(0).getText());
    }
}
