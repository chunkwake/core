package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.papermc.paper.datacomponent.DataComponentTypes;
import java.nio.file.Path;
import org.bukkit.Material;
import org.bukkit.attribute.Attribute;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Свойства предметов из ванильных компонентов и семантика {@code CraftInventory}. */
class ItemTypeAndInventoryTest {
    @BeforeAll
    static void server() {
        RegistriesTest.vanillaSourceIfPresent();
        ChunkwakeServer server = new ChunkwakeServer(Path.of("world"));
        if (org.bukkit.Bukkit.getServer() == null) {
            org.bukkit.Bukkit.setServer(server.api);
        }
    }

    @Test
    void materialAnswersComeFromDefaultComponents() {
        assertEquals(1561, Material.DIAMOND_SWORD.getMaxDurability());
        assertEquals(0, Material.STONE.getMaxDurability());
        assertTrue(Material.APPLE.isEdible());
        assertFalse(Material.STONE.isEdible());
        assertEquals(1600, Material.COAL.asItemType().getBurnDuration());
        assertTrue(Material.OAK_PLANKS.isFuel());
        assertFalse(Material.STONE.isFuel());
        assertEquals(0.65f, Material.APPLE.getCompostChance());
        assertEquals(Material.BUCKET, Material.LAVA_BUCKET.getCraftingRemainingItem());
        var sword = Material.IRON_SWORD.getDefaultAttributeModifiers(EquipmentSlot.HAND);
        assertEquals(5.0, sword.get(Attribute.ATTACK_DAMAGE).iterator().next().getAmount());
        assertTrue(Material.IRON_SWORD.getDefaultAttributeModifiers(EquipmentSlot.HEAD).isEmpty());
    }

    @Test
    void dataComponentsOverrideDefaults() {
        StackImpl sword = new StackImpl(Material.DIAMOND_SWORD, 1);
        assertEquals(1561, sword.getData(DataComponentTypes.MAX_DAMAGE));
        assertTrue(sword.hasData(DataComponentTypes.ENCHANTABLE));
        assertFalse(sword.isDataOverridden(DataComponentTypes.MAX_DAMAGE));

        sword.setData(DataComponentTypes.MAX_DAMAGE, 10);
        sword.setData(DataComponentTypes.CUSTOM_NAME, net.kyori.adventure.text.Component.text("n"));
        sword.setData(DataComponentTypes.GLIDER);
        assertEquals(10, sword.getData(DataComponentTypes.MAX_DAMAGE));
        assertTrue(sword.getItemMeta().isGlider());
        assertEquals(sword, StackImpl.parse(StackImpl.line(sword)));

        sword.unsetData(DataComponentTypes.ENCHANTABLE);
        assertFalse(sword.hasData(DataComponentTypes.ENCHANTABLE));
        assertTrue(sword.isDataOverridden(DataComponentTypes.ENCHANTABLE));
        sword.resetData(DataComponentTypes.ENCHANTABLE);
        sword.resetData(DataComponentTypes.MAX_DAMAGE);
        assertEquals(1561, sword.getData(DataComponentTypes.MAX_DAMAGE));
        assertTrue(sword.hasData(DataComponentTypes.ENCHANTABLE));

        StackImpl stew = new StackImpl(Material.MUSHROOM_STEW, 1);
        assertEquals(6, stew.getData(DataComponentTypes.FOOD).nutrition());
        assertEquals(Material.BOWL, stew.getData(DataComponentTypes.USE_REMAINDER).transformInto().getType());
    }

    private static final class Slots extends InventoryBase {
        final ItemStack[] slots = new ItemStack[5];

        @Override public int getSize() { return slots.length; }
        @Override public int getMaxStackSize() { return 99; }
        @Override public ItemStack getItem(int i) { return slots[i]; }
        @Override public void setItem(int i, ItemStack item) { slots[i] = item; }
        @Override public ItemStack[] getContents() { return slots.clone(); }
        /** Последний слот — «броня». */
        @Override public ItemStack[] getStorageContents() { return java.util.Arrays.copyOf(slots, 4); }
    }

    private static ItemStack stone(int n) {
        return new StackImpl(Material.STONE, n);
    }

    @Test
    void addFillsPartialStacksThenEmptyAndReportsLeftover() {
        Slots inv = new Slots();
        inv.slots[1] = stone(60);
        ItemStack given = stone(200);
        var left = inv.addItem(given);
        assertEquals(64, inv.slots[1].getAmount());
        assertEquals(64, inv.slots[0].getAmount());
        assertEquals(64, inv.slots[2].getAmount());
        assertEquals(64, inv.slots[3].getAmount());
        assertNull(inv.slots[4]);
        assertEquals(4, left.get(0).getAmount());
        assertEquals(200, given.getAmount());
        assertEquals(100, inv.addItem(stone(100)).get(0).getAmount());
    }

    @Test
    void containsDistinguishesExactStacksFromSimilarItems() {
        Slots inv = new Slots();
        inv.slots[0] = stone(10);
        inv.slots[2] = stone(10);
        inv.slots[4] = stone(10);
        assertTrue(inv.contains(stone(10), 2));
        assertFalse(inv.contains(stone(20)));
        assertFalse(inv.contains(stone(10), 3));
        assertTrue(inv.containsAtLeast(stone(1), 20));
        assertFalse(inv.containsAtLeast(stone(1), 21));
        assertTrue(inv.contains(Material.STONE, 20));
        assertEquals(2, inv.all(Material.STONE).size());

        assertEquals(5, inv.removeItem(stone(25)).get(0).getAmount());
        assertEquals(10, inv.slots[4].getAmount());
        assertTrue(inv.removeItemAnySlot(stone(4)).isEmpty());
        assertEquals(6, inv.slots[4].getAmount());

        var it = inv.iterator();
        it.next();
        it.set(stone(7));
        assertEquals(7, inv.slots[0].getAmount());
    }
}
