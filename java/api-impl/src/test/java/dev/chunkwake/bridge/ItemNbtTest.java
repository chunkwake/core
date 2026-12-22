package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.LinkedHashMap;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.minecraft.core.component.DataComponents;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.TagParser;
import net.minecraft.world.item.component.CustomData;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.persistence.PersistentDataType;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Компоненты предмета (ItemStack.CODEC) и PDC-мост для NBT-API. */
final class ItemNbtTest {
    @BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    @Test
    void codecEncodesComponentsAndDecodesLegacyTag() {
        StackImpl stack = new StackImpl(Material.STONE, 1);
        ItemMeta meta = stack.getItemMeta();
        meta.displayName(Component.text("Test Item"));
        meta.lore(List.of(Component.text("Firest Line"), Component.text("Second Line")));
        stack.setItemMeta(meta);

        net.minecraft.world.item.ItemStack nms =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(stack);
        CompoundTag encoded = (CompoundTag) encode(nms);
        assertNotNull(encoded.get("components"));
        CompoundTag components = (CompoundTag) encoded.get("components");
        assertTrue(components.contains("minecraft:custom_name"));
        assertTrue(components.contains("minecraft:lore"));
        assertTrue(components.toString().contains("Firest Line"));

        net.minecraft.world.item.ItemStack decoded = decode(encoded);
        org.bukkit.inventory.ItemStack back =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(decoded);
        assertEquals("Test Item", back.getItemMeta().getDisplayName());
        assertTrue(stack.isSimilar(back));

        // NBT-API меняет components у NBT-предмета, затем предмет собирается заново.
        CompoundTag modified = (CompoundTag) components.copy();
        ListTag name = new ListTag();
        CompoundTag text = new CompoundTag();
        text.putString("text", "foobar");
        text.putBoolean("italic", false);
        name.add(text);
        modified.put("minecraft:custom_name", name);
        encoded.put("components", modified);
        org.bukkit.inventory.ItemStack rebuilt =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(decode(encoded));
        assertEquals("foobar", rebuilt.getItemMeta().getDisplayName());

        CompoundTag legacy = TagParser.parseCompoundFully(
                "{id:cobblestone,Count:42,tag:{display:{Name:\"test\"}}}");
        net.minecraft.world.item.ItemStack old = decode(legacy);
        org.bukkit.inventory.ItemStack oldBukkit =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(old);
        assertEquals(Material.COBBLESTONE, oldBukkit.getType());
        assertEquals(42, oldBukkit.getAmount());
        assertEquals("test", oldBukkit.getItemMeta().getDisplayName());
    }

    @Test
    void customDataSurvivesNmsComponentRoundTrip() {
        StackImpl stack = new StackImpl(Material.STONE, 1);
        net.minecraft.world.item.ItemStack nms =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(stack);
        CompoundTag tag = new CompoundTag();
        tag.putString("SomeKey", "SomeValue");
        tag.putInt("Count", 7);
        nms.set(DataComponents.CUSTOM_DATA, CustomData.of(tag));

        org.bukkit.inventory.ItemStack bukkit =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(nms);
        CompoundTag custom = ItemBridge.customData(bukkit);
        assertNotNull(custom);
        assertEquals("SomeValue", custom.getStringOr("SomeKey", ""));
        assertEquals(7, custom.getIntOr("Count", 0));

        net.minecraft.world.item.ItemStack copy =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(bukkit);
        CustomData restored = copy.get(DataComponents.CUSTOM_DATA);
        assertNotNull(restored);
        assertEquals("SomeValue", restored.copyTag().getStringOr("SomeKey", ""));

        copy.set(DataComponents.CUSTOM_DATA, null);
        org.bukkit.inventory.ItemStack cleared =
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(copy);
        CompoundTag afterClear = ItemBridge.customData(cleared);
        assertTrue(afterClear == null || afterClear.isEmpty());
    }

    @Test
    void pdcIsCraftPersistentDataContainerForNbtApi() {
        PdcImpl pdc = new PdcImpl(new LinkedHashMap<>());
        assertInstanceOf(org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer.class, pdc.api);
        NamespacedKey key = new NamespacedKey("test", "key");
        pdc.api.set(key, PersistentDataType.STRING, "value");
        assertEquals("value", pdc.api.get(key, PersistentDataType.STRING));

        CompoundTag root = pdc.toTagCompound();
        assertEquals("value", root.getStringOr("test:key", ""));

        CompoundTag replacement = new CompoundTag();
        replacement.putString("Foo", "Bar");
        replacement.put("n", IntTag.valueOf(3));
        pdc.putAll(replacement);
        assertEquals("Bar", pdc.toTagCompound().getStringOr("Foo", ""));
        assertEquals(3, pdc.toTagCompound().getIntOr("n", 0));
        assertEquals(2, pdc.tags.size());
    }

    @SuppressWarnings("unchecked")
    private static CompoundTag encode(net.minecraft.world.item.ItemStack stack) {
        var result = net.minecraft.world.item.ItemStack.CODEC.encode(stack, null, null);
        return (CompoundTag) result.result().orElseThrow();
    }

    @SuppressWarnings("unchecked")
    private static net.minecraft.world.item.ItemStack decode(CompoundTag tag) {
        var result = net.minecraft.world.item.ItemStack.CODEC.decode(null, tag);
        return result.result().orElseThrow().getFirst();
    }
}
