package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.google.gson.JsonObject;
import io.papermc.paper.dialog.Dialog;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.data.EnchantmentRegistryEntry;
import io.papermc.paper.registry.data.dialog.DialogBase;
import io.papermc.paper.registry.data.dialog.type.DialogType;
import io.papermc.paper.registry.event.RegistryEvents;
import io.papermc.paper.registry.tag.TagKey;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import org.bukkit.damage.DamageScaling;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

class RegistryEditTest {

    @TempDir
    Path root;

    @AfterEach
    void forget() {
        RegistryEdit.clear();
    }

    private void write(String path, String json) throws IOException {
        Path file = root.resolve(path);
        Files.createDirectories(file.getParent());
        Files.writeString(file, json);
    }

    @Test
    void composeAndEntryAddProduceDatapackFiles() throws IOException {
        write("data/minecraft/enchantment/sharpness.json", """
                {"description":{"translate":"enchantment.minecraft.sharpness"},
                 "supported_items":"#minecraft:enchantable/sharp_weapon","weight":10,"max_level":5,
                 "min_cost":{"base":1,"per_level_above_first":11},
                 "max_cost":{"base":21,"per_level_above_first":11},
                 "anvil_cost":1,"slots":["mainhand"],"effects":{"minecraft:damage":[]}}""");
        write("data/minecraft/enchantment/mending.json", "{\"max_level\":1}");

        List<String> added = new ArrayList<>();
        int[] seen = {0};
        RegistryEdit.register(RegistryEvents.ENCHANTMENT.entryAdd().newHandler(event -> {
            seen[0]++;
            assertEquals(5, event.builder().maxLevel());
            event.builder().maxLevel(20);
        }).filter(TypedKey.create(RegistryKey.ENCHANTMENT, Key.key("minecraft:sharpness"))));
        RegistryEdit.register(RegistryEvents.ENCHANTMENT.entryAdd().newHandler(
                event -> added.add(event.key().key().asString())));
        RegistryEdit.register(RegistryEvents.ENCHANTMENT.compose().newHandler(event -> {
            event.registry().register(TypedKey.create(RegistryKey.ENCHANTMENT, Key.key("test:zap")), b -> b
                    .description(Component.text("Zap"))
                    .supportedItems(event.getOrCreateTag(TagKey.create(RegistryKey.ITEM, "test:zappable")))
                    .weight(3).maxLevel(2).anvilCost(4)
                    .minimumCost(EnchantmentRegistryEntry.EnchantmentCost.of(5, 6))
                    .maximumCost(EnchantmentRegistryEntry.EnchantmentCost.of(20, 6))
                    .activeSlots(EquipmentSlotGroup.MAINHAND));
            // Без обязательных полей запись не добавляется.
            event.registry().register(TypedKey.create(RegistryKey.ENCHANTMENT, Key.key("test:broken")),
                    b -> b.weight(1));
        }));

        var result = RegistryEdit.run(root, Map.of(
                "enchantment", Map.of("minecraft:in_enchanting_table", List.of("test:zap")),
                "item", Map.of("test:zappable", List.of("minecraft:stick"), "test:unused", List.of("x:y"))));

        assertEquals(1, seen[0]);
        assertTrue(added.contains("test:zap"), added.toString());
        JsonObject sharpness = result.files.get("data/minecraft/enchantment/sharpness.json");
        assertEquals(20, sharpness.get("max_level").getAsInt());
        assertTrue(sharpness.has("effects"));
        JsonObject zap = result.files.get("data/test/enchantment/zap.json");
        assertEquals("#test:zappable", zap.get("supported_items").getAsString());
        assertEquals("[\"mainhand\"]", zap.get("slots").toString());
        assertEquals(6, zap.getAsJsonObject("min_cost").get("per_level_above_first").getAsInt());
        assertTrue(!result.files.containsKey("data/test/enchantment/broken.json"));
        assertTrue(!result.files.containsKey("data/minecraft/enchantment/mending.json"));
        assertEquals("[minecraft:stick]", result.tags.get("data/test/tags/item/zappable.json").toString());
        assertEquals("[test:zap]",
                result.tags.get("data/minecraft/tags/enchantment/in_enchanting_table.json").toString());
        assertTrue(!result.tags.containsKey("data/test/tags/item/unused.json"));
    }

    @Test
    void otherRegistriesUseVanillaFields() {
        RegistryEdit.register(RegistryEvents.PAINTING_VARIANT.compose().newHandler(event -> event.registry()
                .register(TypedKey.create(RegistryKey.PAINTING_VARIANT, Key.key("test:art")),
                        b -> b.width(2).height(1).assetId(Key.key("test:art")))));
        RegistryEdit.register(RegistryEvents.DAMAGE_TYPE.compose().newHandler(event -> event.registry()
                .register(TypedKey.create(RegistryKey.DAMAGE_TYPE, Key.key("test:zap")),
                        b -> b.messageId("zap").exhaustion(0.1f).damageScaling(DamageScaling.NEVER))));
        RegistryEdit.register(RegistryEvents.BANNER_PATTERN.compose().newHandler(event -> event.registry()
                .register(TypedKey.create(RegistryKey.BANNER_PATTERN, Key.key("test:star")),
                        b -> b.assetId(Key.key("test:star")).translationKey("banner.star"))));
        RegistryEdit.register(RegistryEvents.DIALOG.compose().newHandler(event -> event.registry()
                .register(TypedKey.create(RegistryKey.DIALOG, Key.key("test:hello")),
                        b -> b.base(DialogBase.builder(Component.text("Hi")).build())
                                .type(DialogType.notice()))));

        var result = RegistryEdit.run(root, Map.of());

        assertEquals("test:art",
                result.files.get("data/test/painting_variant/art.json").get("asset_id").getAsString());
        assertEquals("never",
                result.files.get("data/test/damage_type/zap.json").get("scaling").getAsString());
        assertEquals("banner.star",
                result.files.get("data/test/banner_pattern/star.json").get("translation_key").getAsString());
        JsonObject dialog = result.files.get("data/test/dialog/hello.json");
        assertEquals("minecraft:notice", dialog.get("type").getAsString());
        assertEquals("close", dialog.get("after_action").getAsString());
        assertEquals("gui.ok",
                dialog.getAsJsonObject("action").getAsJsonObject("label").get("translate").getAsString());
    }
}
