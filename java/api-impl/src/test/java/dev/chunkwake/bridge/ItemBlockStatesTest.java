package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import net.kyori.adventure.text.Component;
import org.bukkit.DyeColor;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Banner;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.Furnace;
import org.bukkit.block.ShulkerBox;
import org.bukkit.block.Sign;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.banner.PatternType;
import org.bukkit.block.sign.Side;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BlockStateMeta;
import org.bukkit.inventory.meta.ShieldMeta;
import org.bukkit.inventory.meta.tags.ItemTagType;
import org.bukkit.persistence.PersistentDataType;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** {@code BlockStateMeta} и старые метки: состояние блока живёт в предмете. */
@SuppressWarnings({"deprecation", "removal"})
class ItemBlockStatesTest {
    @BeforeAll
    static void server() {
        ItemMetaKindsTest.server();
    }

    /** Стопка через строку Rust: так предмет увидит сервер. */
    private static ItemStack wire(ItemStack stack) {
        return StackImpl.parse(StackImpl.line(stack));
    }

    @Test
    void shulkerBoxKeepsItsContents() {
        ItemStack box = new ItemStack(Material.RED_SHULKER_BOX);
        BlockStateMeta meta = (BlockStateMeta) box.getItemMeta();
        assertFalse(meta.hasBlockState());
        ShulkerBox state = (ShulkerBox) meta.getBlockState();
        assertEquals(27, state.getInventory().getSize());
        state.getInventory().setItem(5, new ItemStack(Material.DIAMOND, 7));
        state.getInventory().addItem(new ItemStack(Material.STONE, 64));
        state.setCustomName("Запасы");
        meta.setBlockState(state);
        box.setItemMeta(meta);

        BlockStateMeta again = (BlockStateMeta) wire(box).getItemMeta();
        assertTrue(again.hasBlockState());
        ShulkerBox read = (ShulkerBox) again.getBlockState();
        assertEquals(new ItemStack(Material.DIAMOND, 7), read.getInventory().getItem(5));
        assertEquals(new ItemStack(Material.STONE, 64), read.getInventory().getItem(0));
        assertEquals("Запасы", read.getCustomName());
        read.getInventory().clear();
        again.setBlockState(read);
        assertNull(((ShulkerBox) again.getBlockState()).getInventory().getItem(5));
        again.clearBlockState();
        assertFalse(again.hasBlockState());
    }

    @Test
    void spawnerFurnaceAndSignKeepTheirData() {
        ItemStack spawner = new ItemStack(Material.SPAWNER);
        spawner.editMeta(BlockStateMeta.class, m -> {
            CreatureSpawner s = (CreatureSpawner) m.getBlockState();
            s.setSpawnedType(EntityType.ZOMBIE);
            s.setDelay(77);
            s.getPersistentDataContainer().set(NamespacedKey.fromString("t:a"), PersistentDataType.INTEGER, 3);
            m.setBlockState(s);
        });
        CreatureSpawner s = (CreatureSpawner) ((BlockStateMeta) wire(spawner).getItemMeta()).getBlockState();
        assertEquals(EntityType.ZOMBIE, s.getSpawnedType());
        assertEquals(77, s.getDelay());
        assertEquals(3, s.getPersistentDataContainer().get(NamespacedKey.fromString("t:a"),
                PersistentDataType.INTEGER));

        ItemStack furnace = new ItemStack(Material.FURNACE);
        furnace.editMeta(BlockStateMeta.class, m -> {
            Furnace f = (Furnace) m.getBlockState();
            f.setBurnTime((short) 40);
            f.getInventory().setSmelting(new ItemStack(Material.IRON_ORE));
            m.setBlockState(f);
        });
        Furnace f = (Furnace) ((BlockStateMeta) wire(furnace).getItemMeta()).getBlockState();
        assertEquals(40, f.getBurnTime());
        assertEquals(Material.IRON_ORE, f.getInventory().getSmelting().getType());

        ItemStack sign = new ItemStack(Material.OAK_SIGN);
        sign.editMeta(BlockStateMeta.class, m -> {
            Sign t = (Sign) m.getBlockState();
            t.getSide(Side.FRONT).line(1, Component.text("привет"));
            t.getSide(Side.BACK).setColor(DyeColor.RED);
            t.setWaxed(true);
            m.setBlockState(t);
        });
        Sign t = (Sign) ((BlockStateMeta) wire(sign).getItemMeta()).getBlockState();
        assertEquals(Component.text("привет"), t.getSide(Side.FRONT).line(1));
        assertEquals(DyeColor.RED, t.getSide(Side.BACK).getColor());
        assertTrue(t.isWaxed());
    }

    @Test
    void shieldIsABannerOfItsColor() {
        ItemStack shield = new ItemStack(Material.SHIELD);
        ShieldMeta meta = (ShieldMeta) shield.getItemMeta();
        BlockStateMeta block = assertInstanceOf(BlockStateMeta.class, meta);
        Banner banner = (Banner) block.getBlockState();
        banner.setBaseColor(DyeColor.BLUE);
        banner.addPattern(new Pattern(DyeColor.RED, PatternType.CREEPER));
        block.setBlockState(banner);
        assertEquals(DyeColor.BLUE, meta.getBaseColor());
        assertEquals(PatternType.CREEPER, meta.getPattern(0).getPattern());
        assertEquals(Material.BLUE_BANNER, block.getBlockState().getType());
        assertThrows(IllegalArgumentException.class,
                () -> block.setBlockState(Material.CHEST.createBlockData().createBlockState()));
    }

    @Test
    void customTagContainerIsThePersistentOne() {
        ItemStack stack = new ItemStack(Material.STICK);
        var meta = stack.getItemMeta();
        NamespacedKey key = NamespacedKey.fromString("t:old");
        meta.getCustomTagContainer().setCustomTag(key, ItemTagType.STRING, "x");
        assertEquals("x", meta.getPersistentDataContainer().get(key, PersistentDataType.STRING));
        var tags = meta.getCustomTagContainer();
        var inner = tags.getAdapterContext().newTagContainer();
        inner.setCustomTag(key, ItemTagType.INTEGER, 4);
        tags.setCustomTag(NamespacedKey.fromString("t:box"), ItemTagType.TAG_CONTAINER, inner);
        assertEquals(4, tags.getCustomTag(NamespacedKey.fromString("t:box"), ItemTagType.TAG_CONTAINER)
                .getCustomTag(key, ItemTagType.INTEGER));
        assertTrue(tags.hasCustomTag(key, ItemTagType.STRING));
        tags.removeCustomTag(key);
        assertFalse(tags.hasCustomTag(key, ItemTagType.STRING));
    }
}
