package net.minecraft.nbt;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Optional;
import java.util.Set;

/** NBT-соединение (словарь тегов). */
public final class CompoundTag implements Tag {
    private final Map<String, Tag> tags = new LinkedHashMap<>();

    public Tag put(String key, Tag value) {
        if (key == null) {
            return null;
        }
        if (value == null) {
            return this.tags.remove(key);
        }
        return this.tags.put(key, value);
    }

    public void putByte(String key, byte value) {
        this.put(key, ByteTag.valueOf(value));
    }

    public void putBoolean(String key, boolean value) {
        this.put(key, ByteTag.valueOf(value));
    }

    public void putShort(String key, short value) {
        this.put(key, ShortTag.valueOf(value));
    }

    public void putInt(String key, int value) {
        this.put(key, IntTag.valueOf(value));
    }

    public void putLong(String key, long value) {
        this.put(key, LongTag.valueOf(value));
    }

    public void putFloat(String key, float value) {
        this.put(key, FloatTag.valueOf(value));
    }

    public void putDouble(String key, double value) {
        this.put(key, DoubleTag.valueOf(value));
    }

    public void putString(String key, String value) {
        this.put(key, StringTag.valueOf(value));
    }

    public void putByteArray(String key, byte[] value) {
        this.put(key, new ByteArrayTag(value == null ? new byte[0] : value.clone()));
    }

    public void putIntArray(String key, int[] value) {
        this.put(key, new IntArrayTag(value == null ? new int[0] : value.clone()));
    }

    public void putLongArray(String key, long[] value) {
        this.put(key, new LongArrayTag(value == null ? new long[0] : value.clone()));
    }

    /** {@code CompoundTag.merge(CompoundTag)}: рекурсивно дописывает вложенные compound'ы. */
    public CompoundTag merge(CompoundTag other) {
        if (other == null) {
            return this;
        }
        for (String key : other.keySet()) {
            Tag incoming = other.get(key);
            Tag existing = this.get(key);
            if (incoming instanceof CompoundTag incomingCompound
                    && existing instanceof CompoundTag existingCompound) {
                existingCompound.merge(incomingCompound);
            } else {
                this.put(key, incoming == null ? null : incoming.copy());
            }
        }
        return this;
    }

    @Override
    public CompoundTag copy() {
        CompoundTag copy = new CompoundTag();
        for (Map.Entry<String, Tag> entry : this.tags.entrySet()) {
            Tag value = entry.getValue();
            copy.tags.put(entry.getKey(), value == null ? null : value.copy());
        }
        return copy;
    }

    public Optional<Byte> getByte(String key) {
        return this.get(key) instanceof ByteTag tag
                ? Optional.of(tag.getAsByte()) : Optional.empty();
    }

    public Optional<Boolean> getBoolean(String key) {
        return this.get(key) instanceof ByteTag tag
                ? Optional.of(tag.getAsBoolean()) : Optional.empty();
    }

    public Optional<Short> getShort(String key) {
        return this.get(key) instanceof ShortTag tag
                ? Optional.of(tag.getAsShort()) : Optional.empty();
    }

    public Optional<Integer> getInt(String key) {
        return this.get(key) instanceof IntTag tag
                ? Optional.of(tag.getAsInt()) : Optional.empty();
    }

    public Optional<Long> getLong(String key) {
        return this.get(key) instanceof LongTag tag
                ? Optional.of(tag.getAsLong()) : Optional.empty();
    }

    public Optional<Float> getFloat(String key) {
        return this.get(key) instanceof FloatTag tag
                ? Optional.of(tag.getAsFloat()) : Optional.empty();
    }

    public Optional<Double> getDouble(String key) {
        return this.get(key) instanceof DoubleTag tag
                ? Optional.of(tag.getAsDouble()) : Optional.empty();
    }

    public Optional<String> getString(String key) {
        return this.get(key) instanceof StringTag tag
                ? Optional.of(tag.getAsString()) : Optional.empty();
    }

    public Optional<byte[]> getByteArray(String key) {
        return this.get(key) instanceof ByteArrayTag tag
                ? Optional.of(tag.getAsByteArray()) : Optional.empty();
    }

    public Optional<int[]> getIntArray(String key) {
        return this.get(key) instanceof IntArrayTag tag
                ? Optional.of(tag.getAsIntArray()) : Optional.empty();
    }

    public Optional<long[]> getLongArray(String key) {
        return this.get(key) instanceof LongArrayTag tag
                ? Optional.of(tag.getAsLongArray()) : Optional.empty();
    }

    public Optional<ListTag> getList(String key) {
        return this.get(key) instanceof ListTag tag
                ? Optional.of(tag) : Optional.empty();
    }

    public Optional<CompoundTag> getCompound(String key) {
        return this.get(key) instanceof CompoundTag tag
                ? Optional.of(tag) : Optional.empty();
    }

    public <T> java.util.Optional<T> read(String key,
            com.mojang.serialization.Codec<T> codec) {
        return java.util.Optional.empty();
    }

    /** {@code CompoundTag.remove(String)} (CraftEngine). */
    public Tag remove(String key) {
        return this.tags.remove(key);
    }

    public Tag get(String key) {
        return this.tags.get(key);
    }

    public boolean contains(String key) {
        return this.tags.containsKey(key);
    }

    public Set<String> keySet() {
        return this.tags.keySet();
    }

    public Set<String> getAllKeys() {
        return this.tags.keySet();
    }

    public boolean isEmpty() {
        return this.tags.isEmpty();
    }

    public int size() {
        return this.tags.size();
    }

    public byte getByteOr(String key, byte fallback) {
        return this.get(key) instanceof ByteTag tag ? tag.getAsByte() : fallback;
    }

    public short getShortOr(String key, short fallback) {
        return this.get(key) instanceof ShortTag tag ? tag.getAsShort() : fallback;
    }

    public int getIntOr(String key, int fallback) {
        return this.get(key) instanceof IntTag tag ? tag.getAsInt() : fallback;
    }

    public long getLongOr(String key, long fallback) {
        return this.get(key) instanceof LongTag tag ? tag.getAsLong() : fallback;
    }

    public float getFloatOr(String key, float fallback) {
        return this.get(key) instanceof FloatTag tag ? tag.getAsFloat() : fallback;
    }

    public double getDoubleOr(String key, double fallback) {
        return this.get(key) instanceof DoubleTag tag ? tag.getAsDouble() : fallback;
    }

    public String getStringOr(String key, String fallback) {
        return this.get(key) instanceof StringTag tag ? tag.getAsString() : fallback;
    }

    public boolean getBooleanOr(String key, boolean fallback) {
        return this.get(key) instanceof ByteTag tag ? tag.getAsBoolean() : fallback;
    }

    public CompoundTag getCompoundOrEmpty(String key) {
        return this.get(key) instanceof CompoundTag tag ? tag : new CompoundTag();
    }

    public ListTag getListOrEmpty(String key) {
        return this.get(key) instanceof ListTag tag ? tag : new ListTag();
    }

    @Override
    public byte getId() {
        return TAG_COMPOUND;
    }

    @Override
    public TagType<?> getType() {
        return TagType.COMPOUND;
    }

    @Override
    public String toString() {
        StringBuilder out = new StringBuilder("{");
        boolean first = true;
        for (Map.Entry<String, Tag> entry : this.tags.entrySet()) {
            if (!first) {
                out.append(',');
            }
            first = false;
            appendKey(out, entry.getKey());
            out.append(':');
            appendSnbt(out, entry.getValue());
        }
        return out.append('}').toString();
    }

    private static void appendKey(StringBuilder out, String key) {
        if (key != null && key.matches("[A-Za-z0-9._+-]+")) {
            out.append(key);
            return;
        }
        out.append('"');
        appendEscaped(out, key);
        out.append('"');
    }

    private static void appendEscaped(StringBuilder out, String text) {
        if (text == null) {
            return;
        }
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '"' || c == '\\') {
                out.append('\\');
            }
            out.append(c);
        }
    }

    private static void appendSnbt(StringBuilder out, Tag tag) {
        if (tag == null) {
            out.append("null");
        } else if (tag instanceof CompoundTag compound) {
            out.append(compound.toString());
        } else if (tag instanceof ListTag list) {
            out.append('[');
            for (int i = 0; i < list.size(); i++) {
                if (i > 0) {
                    out.append(',');
                }
                appendSnbt(out, list.get(i));
            }
            out.append(']');
        } else if (tag instanceof StringTag string) {
            out.append('"');
            appendEscaped(out, string.getAsString());
            out.append('"');
        } else if (tag instanceof ByteTag value) {
            out.append(value.getAsByte()).append('b');
        } else if (tag instanceof ShortTag value) {
            out.append(value.getAsShort()).append('s');
        } else if (tag instanceof LongTag value) {
            out.append(value.getAsLong()).append('L');
        } else if (tag instanceof FloatTag value) {
            out.append(value.getAsFloat()).append('f');
        } else if (tag instanceof DoubleTag value) {
            out.append(value.getAsDouble()).append('d');
        } else if (tag instanceof ByteArrayTag value) {
            out.append("[B;");
            byte[] bytes = value.getAsByteArray();
            for (int i = 0; i < bytes.length; i++) {
                if (i > 0) {
                    out.append(',');
                }
                out.append(bytes[i]).append('b');
            }
            out.append(']');
        } else if (tag instanceof IntArrayTag value) {
            out.append("[I;");
            int[] ints = value.getAsIntArray();
            for (int i = 0; i < ints.length; i++) {
                if (i > 0) {
                    out.append(',');
                }
                out.append(ints[i]);
            }
            out.append(']');
        } else if (tag instanceof LongArrayTag value) {
            out.append("[L;");
            long[] longs = value.getAsLongArray();
            for (int i = 0; i < longs.length; i++) {
                if (i > 0) {
                    out.append(',');
                }
                out.append(longs[i]).append('L');
            }
            out.append(']');
        } else {
            out.append(tag);
        }
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof CompoundTag tag && java.util.Objects.equals(this.tags, tag.tags);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hashCode(this.tags);
    }
}
