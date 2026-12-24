package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.TextColor;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.ClickEvent;
import net.minecraft.network.chat.HoverEvent;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import net.minecraft.network.protocol.common.custom.DiscardedPayload;
import net.minecraft.resources.Identifier;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

/** Внутренние классы Minecraft, которые зовут JourneyMap и Veinminer. */
class PluginInternalsTest {
    @Test
    void blocksAreCraftBlocks() {
        BlockImpl block = new BlockImpl(null, 3, -7, 11, "minecraft:stone");
        CraftBlock craft = assertInstanceOf(CraftBlock.class, block.api);
        assertEquals(new net.minecraft.core.BlockPos(3, -7, 11), craft.getPosition());
    }

    @Test
    void networkNbtSurvivesTheBuffer() {
        CompoundTag tag = new CompoundTag();
        tag.putString("name", "Дом");
        tag.putInt("x", 42);
        FriendlyByteBuf buffer = new FriendlyByteBuf(Unpooled.buffer());
        buffer.writeNbt(tag).writeNbt(null).writeUtf("journeymap", 16);
        assertEquals(tag.toString(), buffer.readNbt().toString());
        assertNull(buffer.readNbt());
        assertEquals("journeymap", buffer.readUtf(16));
        buffer.writeUtf("слишком длинно");
        assertThrows(RuntimeException.class, () -> buffer.readUtf(4));
    }

    @Test
    void customPayloadGoesOutAsIs() {
        byte[] wire = PacketWire.encode(new ClientboundCustomPayloadPacket(
                new DiscardedPayload(Identifier.parse("a:b"), new byte[] {7, 8})));
        assertArrayEquals(new byte[] {24, 3, 'a', ':', 'b', 7, 8}, wire);
    }

    @Test
    void textKeepsColorAndEvents() {
        Component text = NmsText.adventure(net.minecraft.network.chat.Component.literal("открыть")
                .withColor(0x336699)
                .withStyle(s -> s.withClickEvent(new ClickEvent.RunCommand("/map"))
                        .withHoverEvent(new HoverEvent.ShowText(net.minecraft.network.chat.Component.literal("карта"))))
                .append(net.minecraft.network.chat.Component.translatable("block.minecraft.stone", 5)));
        assertEquals(TextColor.color(0x336699), text.color());
        assertEquals("/map", ((net.kyori.adventure.text.event.ClickEvent.Payload.Text) text.clickEvent().payload())
                .value());
        assertEquals(Component.text("карта"), text.hoverEvent().value());
        assertInstanceOf(net.kyori.adventure.text.TranslatableComponent.class, text.children().getFirst());
    }

    /** Плагины кладут такие значения ключами в {@code HashMap} (JourneyMap — чанки). */
    @Test
    void valuesWithTheSameContentAreEqual() {
        java.util.function.Supplier<java.util.List<Object>> values = () -> java.util.List.of(
                new net.minecraft.world.level.ChunkPos(3, -7),
                new net.minecraft.world.phys.Vec3(1.5, 2, -0.25),
                new net.minecraft.world.phys.AABB(0, 0, 0, 1, 2, 3),
                net.minecraft.network.chat.TextColor.fromRgb(0x112233),
                net.minecraft.network.chat.Component.literal("a").withStyle(net.minecraft.ChatFormatting.RED));
        java.util.List<Object> first = values.get();
        java.util.List<Object> second = values.get();
        for (int i = 0; i < first.size(); i++) {
            assertEquals(first.get(i), second.get(i));
            assertEquals(first.get(i).hashCode(), second.get(i).hashCode());
        }
        assertFalse(new net.minecraft.world.level.ChunkPos(3, 7).equals(first.get(0)));
    }

    @Test
    void codecsKeepNbtNumberTypes() {
        var ops = net.minecraft.nbt.NbtOps.INSTANCE;
        var ints = com.mojang.serialization.Codec.INT.listOf();
        net.minecraft.nbt.Tag list = ints.encodeStart(ops, java.util.List.of(1, 2)).getOrThrow();
        assertInstanceOf(net.minecraft.nbt.IntTag.class, ((net.minecraft.nbt.ListTag) list).get(0));
        assertEquals(java.util.List.of(1, 2), ints.parse(ops, list).getOrThrow());
        assertEquals(java.util.List.of(3, 4),
                ints.parse(ops, new net.minecraft.nbt.IntArrayTag(new int[] {3, 4})).getOrThrow());
        assertInstanceOf(net.minecraft.nbt.LongTag.class,
                com.mojang.serialization.Codec.LONG.encodeStart(ops, 1L << 60).getOrThrow());
        assertEquals(true, com.mojang.serialization.Codec.BOOL
                .parse(ops, net.minecraft.nbt.IntTag.valueOf(1)).getOrThrow());
        // Соединение не портит исходный тег.
        CompoundTag before = new CompoundTag();
        ops.mergeToMap(before, ops.createString("a"), ops.createInt(1)).getOrThrow();
        assertEquals(0, before.size());
    }

    @Test
    void savedDataStaysInsideItsFolder(@TempDir Path folder) {
        var storage = new net.minecraft.world.level.storage.SavedDataStorage(folder);
        var type = new net.minecraft.world.level.saveddata.SavedDataType<Counter>(
                Identifier.parse("test:../../outside"), Counter::new, Counter.CODEC, null);
        assertThrows(IllegalArgumentException.class, () -> storage.get(type));
    }

    @Test
    void savedDataSurvivesRestart(@TempDir Path folder) throws Exception {
        var type = new net.minecraft.world.level.saveddata.SavedDataType<Counter>(
                Identifier.parse("test:nested/counter"), Counter::new, Counter.CODEC, null);
        var storage = new net.minecraft.world.level.storage.SavedDataStorage(folder);
        storage.computeIfAbsent(type).value = 17;
        storage.saveAndJoin();
        assertEquals(17, new net.minecraft.world.level.storage.SavedDataStorage(folder)
                .computeIfAbsent(type).value);
        // Без изменений файл не переписывается.
        Path file = folder.resolve("test/nested/counter.dat");
        Files.delete(file);
        storage.saveAndJoin();
        assertEquals(false, Files.exists(file));
    }

    /** Данные плагина: одно число. */
    static final class Counter extends net.minecraft.world.level.saveddata.SavedData {
        static final com.mojang.serialization.Codec<Counter> CODEC =
                com.mojang.serialization.Codec.INT.fieldOf("value").codec().xmap(Counter::new, c -> c.value);
        int value;

        Counter() {
        }

        Counter(int value) {
            this.value = value;
        }
    }
}
