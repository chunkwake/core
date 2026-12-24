package net.minecraft.nbt;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import com.mojang.datafixers.util.Pair;
import com.mojang.serialization.DataResult;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.JsonOps;
import java.util.stream.Stream;

/** Рабочий DFU {@code NbtOps} поверх NMS NBT-тегов. */
public final class NbtOps implements DynamicOps<Tag> {
    public static final NbtOps INSTANCE = new NbtOps();

    private NbtOps() {
    }

    @Override
    public Tag empty() {
        return EndTag.INSTANCE;
    }

    @Override
    public Tag emptyMap() {
        return new CompoundTag();
    }

    @Override
    public Tag emptyList() {
        return new ListTag();
    }

    @Override
    @SuppressWarnings("unchecked")
    public <U> U convertTo(DynamicOps<U> outOps, Tag input) {
        if (outOps == this) {
            return (U) input;
        }
        return JsonOps.INSTANCE.convertTo(outOps, toJson(input));
    }

    @Override
    public DataResult<Number> getNumberValue(Tag input) {
        if (input instanceof ByteTag tag) {
            return DataResult.success(tag.getAsByte());
        }
        if (input instanceof ShortTag tag) {
            return DataResult.success(tag.getAsShort());
        }
        if (input instanceof IntTag tag) {
            return DataResult.success(tag.getAsInt());
        }
        if (input instanceof LongTag tag) {
            return DataResult.success(tag.getAsLong());
        }
        if (input instanceof FloatTag tag) {
            return DataResult.success(tag.getAsFloat());
        }
        if (input instanceof DoubleTag tag) {
            return DataResult.success(tag.getAsDouble());
        }
        return DataResult.error(() -> "Not a number: " + input);
    }

    @Override
    public Tag createNumeric(Number value) {
        return DoubleTag.valueOf(value.doubleValue());
    }

    // Тип числа сохраняется: целое, ставшее дробным, ваниль прочтёт иначе.
    @Override
    public Tag createByte(byte value) {
        return ByteTag.valueOf(value);
    }

    @Override
    public Tag createShort(short value) {
        return ShortTag.valueOf(value);
    }

    @Override
    public Tag createInt(int value) {
        return IntTag.valueOf(value);
    }

    @Override
    public Tag createLong(long value) {
        return LongTag.valueOf(value);
    }

    @Override
    public Tag createFloat(float value) {
        return FloatTag.valueOf(value);
    }

    @Override
    public Tag createDouble(double value) {
        return DoubleTag.valueOf(value);
    }

    @Override
    public Tag createByteList(java.nio.ByteBuffer input) {
        java.nio.ByteBuffer source = input.duplicate().clear();
        byte[] bytes = new byte[source.capacity()];
        source.get(bytes);
        return new ByteArrayTag(bytes);
    }

    @Override
    public Tag createIntList(java.util.stream.IntStream input) {
        return new IntArrayTag(input.toArray());
    }

    @Override
    public Tag createLongList(java.util.stream.LongStream input) {
        return new LongArrayTag(input.toArray());
    }

    @Override
    public DataResult<java.nio.ByteBuffer> getByteBuffer(Tag input) {
        return input instanceof ByteArrayTag array
                ? DataResult.success(java.nio.ByteBuffer.wrap(array.getAsByteArray()))
                : DynamicOps.super.getByteBuffer(input);
    }

    @Override
    public DataResult<java.util.stream.IntStream> getIntStream(Tag input) {
        return input instanceof IntArrayTag array
                ? DataResult.success(java.util.Arrays.stream(array.getAsIntArray()))
                : DynamicOps.super.getIntStream(input);
    }

    @Override
    public DataResult<java.util.stream.LongStream> getLongStream(Tag input) {
        return input instanceof LongArrayTag array
                ? DataResult.success(java.util.Arrays.stream(array.getAsLongArray()))
                : DynamicOps.super.getLongStream(input);
    }

    @Override
    public DataResult<Boolean> getBooleanValue(Tag input) {
        return this.getNumberValue(input).map(number -> number.byteValue() != 0);
    }

    @Override
    public Tag createBoolean(boolean value) {
        return ByteTag.valueOf(value);
    }

    @Override
    public DataResult<String> getStringValue(Tag input) {
        return input instanceof StringTag tag
                ? DataResult.success(tag.getAsString())
                : DataResult.error(() -> "Not a string: " + input);
    }

    @Override
    public Tag createString(String value) {
        return StringTag.valueOf(value);
    }

    @Override
    public DataResult<Tag> mergeToList(Tag prefix, Tag value) {
        return this.mergeToList(prefix, java.util.List.of(value));
    }

    @Override
    public DataResult<Tag> mergeToList(Tag prefix, java.util.List<Tag> values) {
        ListTag list = new ListTag();
        if (this.elements(prefix) instanceof Stream<Tag> known) {
            known.forEach(list::add);
        } else if (!(prefix instanceof EndTag)) {
            return DataResult.error(() -> "mergeToList called with not a list: " + prefix, prefix);
        }
        list.addAll(values);
        return DataResult.success(list);
    }

    /** Элементы списка или числового массива; {@code null} — это не список. */
    private Stream<Tag> elements(Tag input) {
        return switch (input) {
            case ListTag list -> list.stream();
            case ByteArrayTag array -> {
                byte[] bytes = array.getAsByteArray();
                yield java.util.stream.IntStream.range(0, bytes.length).mapToObj(i -> ByteTag.valueOf(bytes[i]));
            }
            case IntArrayTag array -> java.util.Arrays.stream(array.getAsIntArray()).mapToObj(IntTag::valueOf);
            case LongArrayTag array -> java.util.Arrays.stream(array.getAsLongArray()).mapToObj(LongTag::valueOf);
            case null, default -> null;
        };
    }

    @Override
    public DataResult<Tag> mergeToMap(Tag prefix, Tag key, Tag value) {
        return this.mergeToMap(prefix, java.util.Map.of(key, value));
    }

    @Override
    public DataResult<Tag> mergeToMap(Tag prefix, java.util.Map<Tag, Tag> values) {
        return this.merged(prefix, values.entrySet().stream().map(e -> Pair.of(e.getKey(), e.getValue())));
    }

    @Override
    public DataResult<Tag> mergeToMap(Tag prefix, com.mojang.serialization.MapLike<Tag> values) {
        return this.merged(prefix, values.entries());
    }

    /** Новый тег: {@code prefix} принадлежит вызывающему, менять его нельзя. */
    private DataResult<Tag> merged(Tag prefix, Stream<Pair<Tag, Tag>> values) {
        CompoundTag map = new CompoundTag();
        if (prefix instanceof CompoundTag known) {
            known.keySet().forEach(key -> map.put(key, known.get(key)));
        } else if (!(prefix instanceof EndTag)) {
            return DataResult.error(() -> "mergeToMap called with not a map: " + prefix, prefix);
        }
        java.util.List<Tag> wrong = new java.util.ArrayList<>();
        values.forEach(entry -> {
            if (entry.getFirst() instanceof StringTag key) {
                map.put(key.getAsString(), entry.getSecond());
            } else {
                wrong.add(entry.getFirst());
            }
        });
        return wrong.isEmpty() ? DataResult.success(map)
                : DataResult.error(() -> "some keys are not strings: " + wrong, map);
    }

    @Override
    public DataResult<Stream<Pair<Tag, Tag>>> getMapValues(Tag input) {
        if (!(input instanceof CompoundTag tag)) {
            return DataResult.error(() -> "Not a compound: " + input);
        }
        return DataResult.success(tag.keySet().stream()
                .map(key -> Pair.of(StringTag.valueOf(key), tag.get(key))));
    }

    @Override
    public Tag createMap(Stream<Pair<Tag, Tag>> map) {
        CompoundTag tag = new CompoundTag();
        map.forEach(entry -> {
            if (entry.getFirst() instanceof StringTag key) {
                tag.put(key.getAsString(), entry.getSecond());
            }
        });
        return tag;
    }

    @Override
    public DataResult<Stream<Tag>> getStream(Tag input) {
        Stream<Tag> elements = this.elements(input);
        return elements != null ? DataResult.success(elements)
                : DataResult.error(() -> "Not a list: " + input);
    }

    @Override
    public Tag createList(Stream<Tag> input) {
        ListTag list = new ListTag();
        input.forEach(list::add);
        return list;
    }

    @Override
    public Tag remove(Tag input, String key) {
        if (input instanceof CompoundTag tag) {
            CompoundTag copy = new CompoundTag();
            for (String existing : tag.keySet()) {
                if (!existing.equals(key)) {
                    copy.put(existing, tag.get(existing));
                }
            }
            return copy;
        }
        return input;
    }

    /** NBT → Gson (для convertTo). */
    public static JsonElement toJson(Tag tag) {
        if (tag instanceof CompoundTag compound) {
            JsonObject object = new JsonObject();
            for (String key : compound.keySet()) {
                object.add(key, toJson(compound.get(key)));
            }
            return object;
        }
        if (tag instanceof ListTag list) {
            JsonArray array = new JsonArray();
            for (Tag element : list) {
                array.add(toJson(element));
            }
            return array;
        }
        if (tag instanceof StringTag string) {
            return new JsonPrimitive(string.getAsString());
        }
        if (tag instanceof ByteTag number) {
            return new JsonPrimitive(number.getAsBoolean());
        }
        if (tag instanceof ShortTag number) {
            return new JsonPrimitive(number.getAsShort());
        }
        if (tag instanceof IntTag number) {
            return new JsonPrimitive(number.getAsInt());
        }
        if (tag instanceof LongTag number) {
            return new JsonPrimitive(number.getAsLong());
        }
        if (tag instanceof FloatTag number) {
            return new JsonPrimitive(number.getAsFloat());
        }
        if (tag instanceof DoubleTag number) {
            return new JsonPrimitive(number.getAsDouble());
        }
        return new JsonPrimitive(String.valueOf(tag));
    }

    @Override
    public String toString() {
        return "NBT";
    }
}
