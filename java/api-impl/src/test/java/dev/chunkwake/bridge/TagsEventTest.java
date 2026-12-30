package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.tag.TagKey;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import org.bukkit.block.BlockType;
import org.junit.jupiter.api.Test;

/** Теги датапака доступны TAGS-регистратору. */
final class TagsEventTest {
    @Test
    void postFlattenRegistrarSeesDatapackTags() throws Exception {
        Path pack = Files.createTempDirectory("chunkwake-tags");
        Path tags = pack.resolve("data/test/tags/block");
        Files.createDirectories(tags);
        Files.writeString(tags.resolve("ores.json"),
                "{\"replace\":true,\"values\":[\"minecraft:stone\",\"minecraft:dirt\"]}");
        try {
            new Tags.Registrar("test").discoverPack(pack, "pack", configurer -> configurer.autoEnableOnServerStart(true));
            Tags.PostRegistrar<BlockType> registrar =
                    new Tags.PostRegistrar<>(RegistryKey.BLOCK);
            TagKey<BlockType> key = TagKey.create(RegistryKey.BLOCK, "test:ores");
            assertTrue(registrar.hasTag(key));
            assertEquals(2, registrar.getTag(key).size());
            assertTrue(registrar.getAllTags().containsKey(key));

            registrar.setTag(key, List.of(
                    TypedKey.create(RegistryKey.BLOCK, "minecraft:stone")));
            assertEquals(1, registrar.getTag(key).size());
        } finally {
            try (var paths = Files.walk(pack)) {
                paths.sorted(java.util.Comparator.reverseOrder()).forEach(path -> {
                    try {
                        Files.deleteIfExists(path);
                    } catch (java.io.IOException ignored) {
                        // временный каталог
                    }
                });
            }
        }
    }

    /** Включённый пак ложится в каталог мира, найденный без {@code autoEnable} — нет. */
    @Test
    void onlyEnabledPacksReachTheCore(@org.junit.jupiter.api.io.TempDir Path dir) throws Exception {
        Path pack = dir.resolve("pack");
        Files.createDirectories(pack.resolve("data/test/dimension_type"));
        Files.writeString(pack.resolve("data/test/dimension_type/deep.json"), "{}");
        Path world = dir.resolve("world");
        var registrar = new Tags.Registrar("test");
        registrar.discoverPack(pack, "off", null);
        int before = Tags.unpack(world).size();
        registrar.discoverPack(pack, "on", configurer -> configurer.autoEnableOnServerStart(true));
        try {
            List<String> packs = Tags.unpack(world);
            assertEquals(before + 1, packs.size());
            assertEquals("{}", Files.readString(Path.of(packs.getLast()).resolve("data/test/dimension_type/deep.json")));
        } finally {
            registrar.removeDiscoveredPack("test/on");
        }
        assertEquals(before, Tags.unpack(world).size());
    }
}
