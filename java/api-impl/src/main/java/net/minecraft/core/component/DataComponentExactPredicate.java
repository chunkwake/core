package net.minecraft.core.component;

import com.mojang.serialization.Codec;
import net.minecraft.network.codec.StreamCodec;

/** NMS {@code DataComponentExactPredicate}: стаб для CraftEngine. */
public class DataComponentExactPredicate
        implements java.util.function.Predicate<DataComponentGetter> {
    public static final Codec<DataComponentExactPredicate> CODEC =
            net.minecraft.util.ExtraCodecs.unit(new DataComponentExactPredicate());
    public static final StreamCodec<DataComponentExactPredicate> STREAM_CODEC =
            StreamCodec.unit(new DataComponentExactPredicate());
    public static final DataComponentExactPredicate EMPTY = new DataComponentExactPredicate();

    public DataComponentExactPredicate() {
    }

    public static DataComponentExactPredicate allOf(DataComponentMap map) {
        return new DataComponentExactPredicate();
    }

    public static DataComponentExactPredicate expect(DataComponentType<?> type, Object value) {
        return new DataComponentExactPredicate();
    }

    public static Builder builder() {
        return new Builder();
    }

    public boolean alwaysMatches() {
        return true;
    }

    public boolean isEmpty() {
        return true;
    }

    @Override
    public boolean test(DataComponentGetter getter) {
        return true;
    }

    public static final class Builder {
        public Builder expect(DataComponentType<?> type, Object value) {
            return this;
        }

        public DataComponentExactPredicate build() {
            return new DataComponentExactPredicate();
        }
    }
}
