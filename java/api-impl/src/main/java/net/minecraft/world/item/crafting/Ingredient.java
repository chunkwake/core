package net.minecraft.world.item.crafting;

/** NMS {@code Ingredient}: набор входных предметов. */
public class Ingredient {
    /** {@code Ingredient.CONTENTS_STREAM_CODEC} (26.3, ClientboundUpdateRecipesPacket). */
    public static final net.minecraft.network.codec.StreamCodec<Object> CONTENTS_STREAM_CODEC =
            net.minecraft.network.codec.StreamCodec.unit(null);
    public static final net.minecraft.network.codec.StreamCodec<Ingredient> STREAM_CODEC =
            net.minecraft.network.codec.StreamCodec.unit(null);

    public Ingredient() {
    }

    /** {@code Ingredient.ofStacks(List)} (CraftEngine). */
    public static Ingredient ofStacks(java.util.List<net.minecraft.world.item.ItemStack> stacks) {
        return new Ingredient();
    }

    /** {@code Ingredient.of(Stream)} (CraftEngine). */
    public static Ingredient of(java.util.stream.Stream<net.minecraft.world.item.ItemStack> stacks) {
        return new Ingredient();
    }

    /** {@code Ingredient.of(ItemLike...)} (CraftEngine). */
    public static Ingredient of(net.minecraft.world.level.ItemLike... items) {
        return new Ingredient();
    }

    /** {@code Ingredient.test(ItemStack)} (CraftEngine). */
    public boolean test(net.minecraft.world.item.ItemStack stack) {
        return false;
    }
}
