package dev.chunkwake.bridge;

import net.minecraft.nbt.CompoundTag;

/**
 * Публичный мост Bukkit-стеков к приватной реализации {@link StackImpl}
 * ({@code id count [json]}) и NBT-компонентам {@code ItemStack.CODEC}.
 */
public final class ItemBridge {
    private ItemBridge() {
    }

    /** Сериализованная стопка ({@code id count [json]}) для {@code null} или пустой — {@code null}. */
    public static String line(org.bukkit.inventory.ItemStack stack) {
        return StackImpl.line(stack);
    }

    /** Восстанавливает Bukkit-стопку из {@link #line}. */
    public static org.bukkit.inventory.ItemStack parse(String line) {
        return StackImpl.parse(line);
    }

    /** NBT-компоненты предмета из сериализованной меты {@link #line}. */
    public static CompoundTag componentsFromMeta(String meta) {
        return ItemNbtCodec.componentsFromLine(meta);
    }

    /** Строка предмета из NBT-компонентов и/или legacy-тега {@code tag}. */
    public static String lineFromComponents(String id, int count, CompoundTag components,
            CompoundTag legacyTag) {
        return ItemNbtCodec.lineFromComponents(id, count, components, legacyTag);
    }

    /** {@code custom_data} предмета (пустой {@code null}, если данных нет). */
    public static CompoundTag customData(org.bukkit.inventory.ItemStack stack) {
        if (stack == null) {
            return null;
        }
        StackImpl.Data data = StackImpl.data(stack);
        if (data.customOut().isEmpty()) {
            return null;
        }
        return ItemNbtCodec.mapToCompound(data.customOut());
    }

    /** Копия стопки как CraftItemStack (наша реализация) — для asCraftMirror. */
    public static org.bukkit.inventory.ItemStack asCraftStack(org.bukkit.inventory.ItemStack stack) {
        if (stack == null) {
            return new StackImpl(org.bukkit.Material.AIR, 0);
        }
        if (stack instanceof StackImpl) {
            return stack;
        }
        return new StackImpl(stack.getType(), stack.getAmount(), StackImpl.data(stack).copy());
    }

    /** Копия стопки с заменённым {@code custom_data}. */
    public static org.bukkit.inventory.ItemStack withCustomData(
            org.bukkit.inventory.ItemStack stack, CompoundTag custom) {
        if (stack == null) {
            return null;
        }
        StackImpl.Data data = StackImpl.data(stack).copy();
        data.custom = custom == null
                ? new java.util.LinkedHashMap<>()
                : ItemNbtCodec.compoundToMap(custom);
        return new StackImpl(stack.getType(), stack.getAmount(), data);
    }
}
