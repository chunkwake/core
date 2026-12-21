package org.bukkit.craftbukkit.inventory;

/** CraftBukkit {@code CraftComplexRecipe} (CraftEngine). */
public class CraftComplexRecipe {
    /** Поле, которое ищет CraftEngine (CraftComplexRecipeProxy#getRecipe). */
    public net.minecraft.world.item.crafting.Recipe recipe;

    public CraftComplexRecipe() {
    }

    public CraftComplexRecipe(net.minecraft.world.item.crafting.Recipe recipe) {
        this.recipe = recipe;
    }

    public net.minecraft.world.item.crafting.Recipe getRecipe() {
        return this.recipe;
    }
}
