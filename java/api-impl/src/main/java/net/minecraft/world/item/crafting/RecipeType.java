package net.minecraft.world.item.crafting;

/** NMS {@code RecipeType} (CraftEngine): интерфейс, как в 26.3. */
public interface RecipeType<T extends Recipe> {
    RecipeType<CraftingRecipe> CRAFTING = () -> "crafting";
    RecipeType<SmeltingRecipe> SMELTING = () -> "smelting";
    RecipeType<BlastingRecipe> BLASTING = () -> "blasting";
    RecipeType<SmokingRecipe> SMOKING = () -> "smoking";
    RecipeType<CampfireCookingRecipe> CAMPFIRE_COOKING = () -> "campfire_cooking";
    RecipeType<StonecutterRecipe> STONECUTTING = () -> "stonecutting";
    RecipeType<SmithingRecipe> SMITHING = () -> "smithing";
    RecipeType<BrewingRecipe> BREWING = () -> "brewing";

    String id();

    static <T extends Recipe> RecipeType<T> register(String id) {
        return () -> id;
    }
}
