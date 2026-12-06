package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import org.bukkit.Material;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ArmorMeta;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.inventory.meta.LeatherArmorMeta;
import org.bukkit.inventory.meta.MapMeta;
import org.bukkit.inventory.meta.components.CustomModelDataComponent;
import org.junit.jupiter.api.Test;

/** Legacy {@code ItemMeta}: integer {@code CustomModelData} и {@code Unbreakable}. */
class LegacyItemMetaTest {
    private static StackImpl sword() {
        return new StackImpl(Material.DIAMOND_SWORD, 1);
    }

    @Test
    void customModelDataAndUnbreakableSetGetClear() {
        StackImpl stack = sword();
        ItemMeta meta = stack.getItemMeta();
        assertNotNull(meta);
        assertFalse(meta.hasCustomModelData());
        assertFalse(meta.hasCustomModelDataComponent());
        assertFalse(meta.isUnbreakable());
        assertEquals(0, meta.getCustomModelData());

        meta.setCustomModelData(1234);
        meta.setUnbreakable(true);
        assertTrue(meta.hasCustomModelData());
        assertTrue(meta.hasCustomModelDataComponent());
        assertEquals(1234, meta.getCustomModelData());
        assertTrue(meta.isUnbreakable());

        stack.setItemMeta(meta);
        ItemMeta back = stack.getItemMeta();
        assertEquals(1234, back.getCustomModelData());
        assertTrue(back.isUnbreakable());

        ItemMeta copy = back.clone();
        assertEquals(1234, copy.getCustomModelData());
        assertTrue(copy.isUnbreakable());
        copy.setCustomModelData(null);
        copy.setUnbreakable(false);
        assertFalse(copy.hasCustomModelData());
        assertFalse(copy.hasCustomModelDataComponent());
        assertFalse(copy.isUnbreakable());
        assertEquals(0, copy.getCustomModelData());
    }

    @Test
    void customModelDataComponentMirrorsLegacyInteger() {
        StackImpl stack = sword();
        ItemMeta meta = stack.getItemMeta();
        CustomModelDataComponent component = meta.getCustomModelDataComponent();
        assertNotNull(component);
        assertTrue(component.getFloats().isEmpty());

        component.setFloats(List.of(7.0f));
        assertEquals(7, meta.getCustomModelData());
        assertEquals(List.of(7.0f), meta.getCustomModelDataComponent().getFloats());

        meta.setCustomModelData(9);
        assertEquals(List.of(9.0f), meta.getCustomModelDataComponent().getFloats());

        component.setFloats(List.of());
        assertFalse(meta.hasCustomModelData());
        meta.setCustomModelData(3);
        meta.setCustomModelDataComponent(null);
        assertFalse(meta.hasCustomModelData());
    }

    @Test
    void bridgeLineRoundTripPreservesLegacyFields() {
        StackImpl stack = sword();
        ItemMeta meta = stack.getItemMeta();
        meta.setCustomModelData(-42);
        meta.setUnbreakable(true);
        stack.setItemMeta(meta);

        String line = StackImpl.line(stack);
        assertTrue(line.contains("\"custom_model_data\":-42"), line);
        assertTrue(line.contains("\"unbreakable\":true"), line);

        ItemStack parsed = StackImpl.parse(line);
        assertEquals(Material.DIAMOND_SWORD, parsed.getType());
        assertTrue(stack.isSimilar(parsed));
        ItemMeta back = parsed.getItemMeta();
        assertEquals(-42, back.getCustomModelData());
        assertTrue(back.isUnbreakable());

        // Ключи, которые пишет Rust-сервер, читаются и без остальных компонентов.
        ItemStack raw = StackImpl.parse(
                "minecraft:stone 2 {\"custom_model_data\":5,\"unbreakable\":true}");
        ItemMeta rawMeta = raw.getItemMeta();
        assertEquals(5, rawMeta.getCustomModelData());
        assertTrue(rawMeta.isUnbreakable());
        assertTrue(StackImpl.line(raw).contains("\"custom_model_data\":5"), StackImpl.line(raw));

        ItemMeta cleared = parsed.getItemMeta();
        cleared.setCustomModelData(null);
        cleared.setUnbreakable(false);
        parsed.setItemMeta(cleared);
        assertEquals("minecraft:diamond_sword 1", StackImpl.line(parsed));
    }

    @Test
    void potionEffectsAndColorRoundTripInMetaData() {
        StackImpl.Data data = StackImpl.Data.parse(
                "{\"potion_effects\":[{\"effect\":\"minecraft:speed\",\"amplifier\":1,"
                + "\"duration\":200,\"ambient\":false,\"particles\":true,\"icon\":true}],"
                + "\"potion_color\":1193046}");
        String json = data.json();
        assertTrue(json.contains("\"potion_effects\""), json);
        assertTrue(json.contains("\"effect\":\"minecraft:speed\""), json);
        assertTrue(json.contains("\"potion_color\":1193046"), json);
        StackImpl.Data back = StackImpl.Data.parse(json);
        assertEquals(data, back);
        assertEquals(1, back.potionEffects.size());
        assertEquals("minecraft:speed", back.potionEffects.get(0).effect());
        assertEquals(1, back.potionEffects.get(0).amplifier());
        assertEquals(200, back.potionEffects.get(0).duration());
        assertEquals(Integer.valueOf(0x123456), back.potionColor);
    }

    @Test
    void attributeModifiersRoundTripInMetaData() {
        StackImpl.Data data = StackImpl.Data.parse(
                "{\"attribute_modifiers\":[{\"attribute\":\"minecraft:generic.attack_damage\","
                + "\"id\":\"minecraft:test_bonus\",\"amount\":2.5,"
                + "\"operation\":\"add_value\",\"slot\":\"mainhand\"}]}");
        String json = data.json();
        assertTrue(json.contains("\"attribute_modifiers\""), json);
        assertTrue(json.contains("\"attribute\":\"minecraft:generic.attack_damage\""), json);
        assertTrue(json.contains("\"amount\":2.5"), json);
        StackImpl.Data back = StackImpl.Data.parse(json);
        assertEquals(data, back);
        assertEquals(1, back.attributeModifiers.size());
        assertEquals("minecraft:test_bonus", back.attributeModifiers.get(0).id());
        assertEquals(2.5, back.attributeModifiers.get(0).amount());
    }

    @Test
    void armorMetaCarriesTrimAndDamageInterfaces() {
        ItemMeta chest = new StackImpl(Material.DIAMOND_CHESTPLATE, 1).getItemMeta();
        assertTrue(chest instanceof ArmorMeta, String.valueOf(chest));
        assertTrue(chest instanceof Damageable, String.valueOf(chest));
        ItemMeta leather = new StackImpl(Material.LEATHER_CHESTPLATE, 1).getItemMeta();
        assertTrue(leather instanceof LeatherArmorMeta, String.valueOf(leather));
        assertTrue(leather instanceof ArmorMeta, String.valueOf(leather));
        assertTrue(leather instanceof Damageable, String.valueOf(leather));
    }

    @Test
    void trimAndDyedColorRoundTripInMetaData() {
        StackImpl.Data data = StackImpl.Data.parse(
                "{\"trim\":{\"material\":\"minecraft:gold\",\"pattern\":\"minecraft:sentry\"},"
                + "\"dyed_color\":16711680}");
        String json = data.json();
        assertTrue(json.contains("\"material\":\"minecraft:gold\""), json);
        assertTrue(json.contains("\"pattern\":\"minecraft:sentry\""), json);
        assertTrue(json.contains("\"dyed_color\":16711680"), json);
        StackImpl.Data back = StackImpl.Data.parse(json);
        assertEquals(data, back);
        assertEquals("minecraft:gold", back.trimMaterial);
        assertEquals("minecraft:sentry", back.trimPattern);
        assertEquals(Integer.valueOf(0xFF0000), back.dyedColor);
    }

    @Test
    void mapIdRoundTripsThroughBridge() {
        StackImpl map = new StackImpl(Material.FILLED_MAP, 1);
        MapMeta mapMeta = (MapMeta) map.getItemMeta();
        assertFalse(mapMeta.hasMapId());
        mapMeta.setMapId(42);
        map.setItemMeta(mapMeta);
        String mapLine = StackImpl.line(map);
        assertTrue(mapLine.contains("\"map_id\":42"), mapLine);
        MapMeta mapBack = (MapMeta) StackImpl.parse(mapLine).getItemMeta();
        assertTrue(mapBack.hasMapId());
        assertEquals(42, mapBack.getMapId());
    }
}
