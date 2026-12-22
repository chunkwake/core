package net.minecraft.nbt;

/** Базовый NMS-тег NBT (в 26.x — интерфейс). */
public interface Tag {
    byte TAG_END = 0;
    byte TAG_BYTE = 1;
    byte TAG_SHORT = 2;
    byte TAG_INT = 3;
    byte TAG_LONG = 4;
    byte TAG_FLOAT = 5;
    byte TAG_DOUBLE = 6;
    byte TAG_BYTE_ARRAY = 7;
    byte TAG_STRING = 8;
    byte TAG_LIST = 9;
    byte TAG_COMPOUND = 10;
    byte TAG_INT_ARRAY = 11;
    byte TAG_LONG_ARRAY = 12;

    byte getId();

    /** {@code Tag.getType()}: тип тега (нужен NBT-API и ванильным сериализаторам). */
    default TagType<?> getType() {
        return TagType.byId(this.getId());
    }

    /** {@code Tag.copy()}: теги-значения неизменяемы, контейнеры копируют содержимое. */
    default Tag copy() {
        return this;
    }

    default String getAsString() {
        return this.toString();
    }
}
