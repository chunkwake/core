package org.bukkit.craftbukkit.inventory;

import net.minecraft.world.item.ItemStack;
import org.bukkit.Material;

/**
 * CraftBukkit-совместимый {@code CraftItemStack}.
 *
 * <p>CraftEngine проверяет {@code instanceof CraftItemStack} и читает поле
 * {@code handle}. Поэтому класс наследует
 * {@link org.bukkit.inventory.ItemStack} и хранит NMS-зеркало.
 */
public class CraftItemStack extends org.bukkit.inventory.ItemStack {
    public ItemStack handle;

    protected CraftItemStack() {
        // no-arg ItemStack(): craftDelegate ещё null; StackImpl перекрывает
        // все методы и не пользуется delegate.
        super();
        this.handle = new ItemStack("minecraft:air", 0);
    }

    protected CraftItemStack(Material material, int amount) {
        // STONE+1 инициализирует craftDelegate, дальше меняем тип/количество.
        super(Material.STONE, 1);
        super.setType(material == null ? Material.AIR : material);
        super.setAmount(Math.max(0, amount));
        this.handle = new ItemStack(
                material == null ? "minecraft:air" : material.getKey().toString(), amount);
    }

    public CraftItemStack(org.bukkit.inventory.ItemStack source) {
        super(Material.STONE, 1);
        super.setType(source == null ? Material.AIR : source.getType());
        super.setAmount(source == null ? 0 : Math.max(0, source.getAmount()));
        if (source != null && source.hasItemMeta()) {
            super.setItemMeta(source.getItemMeta());
        }
        this.handle = asNMSCopy(source);
    }

    public static ItemStack asNMSCopy(org.bukkit.inventory.ItemStack stack) {
        if (stack == null || stack.getType() == Material.AIR) {
            return new ItemStack("minecraft:air", 0);
        }
        if (stack instanceof CraftItemStack craft && craft.handle != null && !craft.handle.isEmpty()) {
            return craft.handle.copy();
        }
        ItemStack nms = new ItemStack(stack.getType().getKey().toString(), stack.getAmount());
        nms.meta = dev.chunkwake.bridge.ItemBridge.line(stack);
        net.minecraft.nbt.CompoundTag custom = dev.chunkwake.bridge.ItemBridge.customData(stack);
        if (custom != null && !custom.isEmpty()) {
            nms.set(net.minecraft.core.component.DataComponents.CUSTOM_DATA,
                    net.minecraft.world.item.component.CustomData.of(custom));
        }
        return nms;
    }

    public static org.bukkit.inventory.ItemStack asCraftCopy(
            org.bukkit.inventory.ItemStack stack) {
        if (stack instanceof CraftItemStack craft) {
            return craft;
        }
        return new CraftItemStack(stack);
    }

    public static org.bukkit.inventory.ItemStack asCraftMirror(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return new org.bukkit.inventory.ItemStack(Material.AIR);
        }
        return dev.chunkwake.bridge.ItemBridge.asCraftStack(asBukkitCopy(stack));
    }

    /** Paper-метод {@code asBukkitMirror}: всегда CraftItemStack. */
    public static org.bukkit.inventory.ItemStack asBukkitMirror(ItemStack stack) {
        return asCraftMirror(stack);
    }

    public static org.bukkit.inventory.ItemStack asBukkitCopy(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return new org.bukkit.inventory.ItemStack(Material.AIR);
        }
        org.bukkit.inventory.ItemStack result;
        if (stack.meta != null && !stack.meta.isEmpty()) {
            org.bukkit.inventory.ItemStack parsed = dev.chunkwake.bridge.ItemBridge.parse(stack.meta);
            if (parsed != null) {
                result = parsed;
            } else {
                Material material = Material.matchMaterial(stack.getItemId());
                result = new org.bukkit.inventory.ItemStack(
                        material == null ? Material.AIR : material, stack.getCount());
            }
        } else {
            Material material = Material.matchMaterial(stack.getItemId());
            result = new org.bukkit.inventory.ItemStack(
                    material == null ? Material.AIR : material, stack.getCount());
        }
        net.minecraft.world.item.component.CustomData custom =
                stack.get(net.minecraft.core.component.DataComponents.CUSTOM_DATA);
        result = dev.chunkwake.bridge.ItemBridge.withCustomData(result,
                custom == null || custom.isEmpty() ? null : custom.copyTag());
        return result;
    }
}
