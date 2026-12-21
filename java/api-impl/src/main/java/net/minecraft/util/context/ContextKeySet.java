package net.minecraft.util.context;

/** NMS {@code ContextKeySet}: набор ключей контекста. */
public class ContextKeySet {
    public static Builder builder() {
        return new Builder();
    }

    public static final class Builder {
        public Builder add(ContextKey<?> key) {
            return this;
        }

        /** {@code ContextKeySet.Builder.required(ContextKey)} (26.3). */
        public Builder required(ContextKey<?> key) {
            return this;
        }

        /** {@code ContextKeySet.Builder.optional(ContextKey)} (26.3). */
        public Builder optional(ContextKey<?> key) {
            return this;
        }

        public ContextKeySet build() {
            return new ContextKeySet();
        }
    }
}
