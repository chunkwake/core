package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.papermc.paper.datacomponent.DataComponentTypes;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.TextDecoration;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataType;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Методы {@code ItemStack}, которые Paper передаёт {@code CraftItemStack}; ожидания — из его кода. */
class ItemStackDelegateTest {
    private static final NamespacedKey KEY = new NamespacedKey("test", "id");

    @BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    private static ItemStack stack(Material type) {
        return new StackImpl(type, 1);
    }

    @Test
    void persistentDataIsEditedOnTheStack() {
        ItemStack s = stack(Material.GLASS);
        assertTrue(s.getPersistentDataContainer().isEmpty());
        assertTrue(s.editPersistentDataContainer(c -> c.set(KEY, PersistentDataType.STRING, "a")));
        assertEquals("a", s.getPersistentDataContainer().get(KEY, PersistentDataType.STRING));
        assertEquals("a", s.getItemMeta().getPersistentDataContainer().get(KEY, PersistentDataType.STRING));
        assertEquals("a", s.clone().getPersistentDataContainer().get(KEY, PersistentDataType.STRING));
        assertTrue(s.editPersistentDataContainer(c -> c.remove(KEY)));
        assertFalse(s.getPersistentDataContainer().has(KEY));
        assertTrue(s.isSimilar(stack(Material.GLASS)));
        assertFalse(stack(Material.AIR).editPersistentDataContainer(c -> { }));
    }

    @Test
    void namesFollowTheVanillaItem() {
        assertEquals("block.minecraft.glass", stack(Material.GLASS).translationKey());
        assertEquals("item.minecraft.bread", stack(Material.BREAD).translationKey());
        Component star = stack(Material.NETHER_STAR).effectiveName();
        assertEquals(NamedTextColor.AQUA, star.color());
        assertEquals(Component.translatable("item.minecraft.nether_star"), star.children().getFirst());
        ItemStack named = stack(Material.BREAD);
        named.editMeta(m -> m.displayName(Component.text("Хлеб")));
        assertEquals(TextDecoration.State.TRUE, named.effectiveName().decoration(TextDecoration.ITALIC));
        assertEquals(Component.text("Хлеб"), named.effectiveName().children().getFirst());
    }

    @Test
    void useDurationComesFromTheComponents() {
        assertEquals(32, stack(Material.BREAD).getMaxItemUseDuration(null));
        assertEquals(40, stack(Material.HONEY_BOTTLE).getMaxItemUseDuration(null));
        assertEquals(72000, stack(Material.BOW).getMaxItemUseDuration(null));
        assertEquals(72000, stack(Material.SHIELD).getMaxItemUseDuration(null));
        assertEquals(140, stack(Material.GOAT_HORN).getMaxItemUseDuration(null));
        assertEquals(0, stack(Material.STONE).getMaxItemUseDuration(null));
    }

    @Test
    void componentsAreCopiedThroughTheFilter() {
        ItemStack from = stack(Material.DIAMOND_SWORD);
        from.setData(DataComponentTypes.CUSTOM_NAME, Component.text("Имя"));
        from.setData(DataComponentTypes.MAX_DAMAGE, 7);
        ItemStack to = stack(Material.DIAMOND_SWORD);
        to.copyDataFrom(from, t -> t == DataComponentTypes.MAX_DAMAGE);
        assertEquals(7, to.getData(DataComponentTypes.MAX_DAMAGE));
        assertNull(to.getData(DataComponentTypes.CUSTOM_NAME));
        assertFalse(from.matchesWithoutData(to, Set.of(), false));
        assertTrue(from.matchesWithoutData(to, Set.of(DataComponentTypes.CUSTOM_NAME), false));
        to.setAmount(2);
        assertFalse(from.matchesWithoutData(to, Set.of(DataComponentTypes.CUSTOM_NAME), false));
        assertTrue(from.matchesWithoutData(to, Set.of(DataComponentTypes.CUSTOM_NAME), true));
    }
}
