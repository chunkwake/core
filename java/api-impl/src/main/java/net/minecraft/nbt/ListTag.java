package net.minecraft.nbt;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;

/** NBT-список. */
public final class ListTag extends java.util.AbstractList<Tag> implements Tag, java.util.RandomAccess {
    private final List<Tag> values = new ArrayList<>();

    public ListTag() {
    }

    @Override
    public Tag get(int index) {
        return this.values.get(index);
    }

    @Override
    public boolean isEmpty() {
        return this.size() == 0;
    }

    public Optional<CompoundTag> getCompound(int index) {
        Tag tag = this.get(index);
        return tag instanceof CompoundTag compound
                ? Optional.of(compound) : Optional.empty();
    }

    public Optional<String> getString(int index) {
        Tag tag = this.get(index);
        return tag instanceof StringTag string
                ? Optional.of(string.getAsString()) : Optional.empty();
    }

    public int size() {
        return this.values.size();
    }

    @Override
    public boolean add(Tag tag) {
        return this.values.add(tag);
    }

    public void add(int index, Tag tag) {
        this.values.add(index, tag);
    }

    @Override
    public Tag set(int index, Tag tag) {
        return this.values.set(index, tag);
    }

    /** {@code ListTag.setTag(int, Tag)} (NBT-API). */
    public boolean setTag(int index, Tag tag) {
        if (index < 0 || index >= this.values.size()) {
            return false;
        }
        this.values.set(index, tag);
        return true;
    }

    /** {@code ListTag.addTag(int, Tag)} (CraftEngine). */
    public boolean addTag(int index, Tag tag) {
        this.add(index, tag);
        return true;
    }

    public Tag remove(int index) {
        return this.values.remove(index);
    }

    @Override
    public ListTag copy() {
        ListTag copy = new ListTag();
        for (Tag value : this.values) {
            copy.values.add(value == null ? null : value.copy());
        }
        return copy;
    }

    public byte getElementType() {
        for (Tag tag : this.values) {
            if (tag != null) {
                return tag.getId();
            }
        }
        return 0;
    }

    @Override
    public byte getId() {
        return TAG_LIST;
    }

    @Override
    public TagType<?> getType() {
        return TagType.LIST;
    }

    @Override
    public String toString() {
        return this.values.toString();
    }
}
