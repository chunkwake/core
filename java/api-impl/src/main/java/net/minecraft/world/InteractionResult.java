package net.minecraft.world;

import net.minecraft.world.item.ItemStack;

/**
 * NMS {@code InteractionResult} 26.3: интерфейс с record-исходами
 * {@code Success}/{@code Fail}/{@code Pass}/{@code TryEmptyHandInteraction}.
 */
public interface InteractionResult {
    enum SwingSource {
        NONE,
        PREDICTED,
        SERVER_ONLY
    }

    record ItemContext(boolean wasItemInteraction, ItemStack heldItemTransformedTo) {
        public static final ItemContext NONE = new ItemContext(false, ItemStack.EMPTY);
        public static final ItemContext DEFAULT = new ItemContext(true, ItemStack.EMPTY);
    }

    record Success(SwingSource swingSource, ItemContext itemContext) implements InteractionResult {
        public boolean shouldSwing() {
            return this.swingSource != SwingSource.NONE;
        }

        @Override
        public boolean consumesAction() {
            return true;
        }

        public Success heldItemTransformedTo(ItemStack stack) {
            return new Success(this.swingSource,
                    new ItemContext(this.itemContext.wasItemInteraction(), stack));
        }

        public Success withoutItem() {
            return new Success(this.swingSource, ItemContext.NONE);
        }

        public boolean wasItemInteraction() {
            return this.itemContext.wasItemInteraction();
        }

        public ItemStack heldItemTransformedTo() {
            return this.itemContext.heldItemTransformedTo();
        }
    }

    record Fail() implements InteractionResult {
    }

    record Pass() implements InteractionResult {
    }

    record TryEmptyHandInteraction() implements InteractionResult {
    }

    Success SUCCESS = new Success(SwingSource.PREDICTED, ItemContext.DEFAULT);
    Success SUCCESS_SERVER = new Success(SwingSource.SERVER_ONLY, ItemContext.DEFAULT);
    Success CONSUME = new Success(SwingSource.NONE, ItemContext.DEFAULT);
    Fail FAIL = new Fail();
    Pass PASS = new Pass();
    TryEmptyHandInteraction TRY_WITH_EMPTY_HAND = new TryEmptyHandInteraction();

    default boolean consumesAction() {
        return false;
    }
}
