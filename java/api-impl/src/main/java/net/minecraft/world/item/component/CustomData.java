package net.minecraft.world.item.component;

import net.minecraft.nbt.CompoundTag;

/** NMS {@code CustomData}. */
public class CustomData {
    public static final CustomData EMPTY = new CustomData(new CompoundTag());

    private final CompoundTag tag;

    private CustomData(CompoundTag tag) {
        this.tag = tag == null ? new CompoundTag() : tag;
    }

    public static CustomData of(CompoundTag tag) {
        return new CustomData(tag == null ? new CompoundTag() : tag.copy());
    }

    public boolean matchedBy(CompoundTag expected) {
        return java.util.Objects.equals(this.tag, expected);
    }

    public static void set(net.minecraft.core.component.DataComponentType<CustomData> type,
            net.minecraft.world.item.ItemStack stack, CompoundTag tag) {
        if (tag == null || tag.isEmpty()) {
            stack.remove(type);
        } else {
            stack.set(type, of(tag));
        }
    }

    public static void update(net.minecraft.core.component.DataComponentType<CustomData> type,
            net.minecraft.world.item.ItemStack stack, java.util.function.Consumer<CompoundTag> updater) {
        CustomData current = stack.getOrDefault(type, EMPTY);
        updater.accept(current.tag);
        set(type, stack, current.tag);
    }

    public CustomData update(java.util.function.Consumer<CompoundTag> updater) {
        CompoundTag copy = this.tag.copy();
        updater.accept(copy);
        return new CustomData(copy);
    }

    public boolean isEmpty() {
        return this.tag.isEmpty();
    }

    public CompoundTag copyTag() {
        return this.tag.copy();
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof CustomData data && java.util.Objects.equals(this.tag, data.tag);
    }

    @Override
    public int hashCode() {
        return this.tag.hashCode();
    }

    @Override
    public String toString() {
        return this.tag.toString();
    }
}
