package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.BlastingRecipe;
import org.bukkit.inventory.CampfireRecipe;
import org.bukkit.inventory.ComplexRecipe;
import org.bukkit.inventory.CookingRecipe;
import org.bukkit.inventory.CraftingRecipe;
import org.bukkit.inventory.FurnaceRecipe;
import org.bukkit.inventory.ItemCraftResult;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.RecipeChoice;
import org.bukkit.inventory.ShapedRecipe;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.inventory.SmithingRecipe;
import org.bukkit.inventory.SmithingTransformRecipe;
import org.bukkit.inventory.SmithingTrimRecipe;
import org.bukkit.inventory.SmokingRecipe;
import org.bukkit.inventory.StonecuttingRecipe;
import org.bukkit.inventory.recipe.CookingBookCategory;
import org.bukkit.inventory.recipe.CraftingBookCategory;

/**
 * Рецепты сервера: перевод между классами Bukkit и JSON ядра
 * ({@code play/plugin_recipes.rs}), запросы {@code recipe …}.
 */
final class Recipes {
    private Recipes() {}

    /** Рецепт, у которого наружу видны только ключ и результат ({@code CraftComplexRecipe}). */
    private record Complex(NamespacedKey getKey, ItemStack result) implements ComplexRecipe {
        @Override public ItemStack getResult() { return result == null ? ItemStack.empty() : result.clone(); }
    }

    private static String ask(String line) {
        return Bridge.world("recipe " + line);
    }

    // --- Bukkit → ядро ---

    private static JsonElement choice(RecipeChoice choice) {
        if (choice == null || choice == RecipeChoice.empty()) {
            return JsonNull.INSTANCE;
        }
        JsonArray list = new JsonArray();
        JsonObject out = new JsonObject();
        switch (choice) {
            case RecipeChoice.ExactChoice exact -> {
                exact.getChoices().forEach(s -> list.add(StackImpl.line(s)));
                out.add("exact", list);
            }
            case RecipeChoice.MaterialChoice materials -> {
                materials.getChoices().forEach(m -> list.add(m.getKey().toString()));
                out.add("items", list);
            }
            case RecipeChoice.ItemTypeChoice types -> {
                types.itemTypes().values().forEach(k -> list.add(k.key().asString()));
                out.add("items", list);
            }
            // Условие плагина ядру не передать: берётся вид образца, сам он идёт в книгу рецептов.
            default -> {
                out.addProperty("sample", StackImpl.line(choice.getItemStack()));
                list.add(choice.getItemStack().getType().getKey().toString());
                out.add("items", list);
            }
        }
        return out;
    }

    private static JsonObject json(Recipe recipe) {
        JsonObject out = new JsonObject();
        if (!(recipe instanceof org.bukkit.Keyed keyed)) {
            return null;
        }
        out.addProperty("id", keyed.getKey().toString());
        if (recipe instanceof CraftingRecipe crafting) {
            out.addProperty("group", crafting.getGroup());
            out.addProperty("category", crafting.getCategory().ordinal());
        }
        switch (recipe) {
            case ShapedRecipe shaped -> {
                out.addProperty("type", "shaped");
                Map<Character, RecipeChoice> choices = shaped.getChoiceMap();
                String[] shape = shaped.getShape();
                out.addProperty("width", shape[0].length());
                JsonArray cells = new JsonArray();
                for (String row : shape) {
                    row.chars().forEach(c -> cells.add(choice(choices.get((char) c))));
                }
                out.add("cells", cells);
            }
            case ShapelessRecipe shapeless -> {
                out.addProperty("type", "shapeless");
                JsonArray list = new JsonArray();
                shapeless.getChoiceList().forEach(c -> list.add(choice(c)));
                out.add("ingredients", list);
            }
            case CookingRecipe<?> cooking -> {
                out.addProperty("type", switch (cooking) {
                    case BlastingRecipe b -> "blasting";
                    case SmokingRecipe s -> "smoking";
                    case CampfireRecipe c -> "campfire_cooking";
                    default -> "smelting";
                });
                out.add("input", choice(cooking.getInputChoice()));
                out.addProperty("time", cooking.getCookingTime());
                out.addProperty("xp", cooking.getExperience());
                out.addProperty("group", cooking.getGroup());
                out.addProperty("category", category(cooking));
            }
            case StonecuttingRecipe stone -> {
                out.addProperty("type", "stonecutting");
                out.add("input", choice(stone.getInputChoice()));
                out.addProperty("group", stone.getGroup());
            }
            case SmithingRecipe smithing -> {
                RecipeChoice template = null;
                if (smithing instanceof SmithingTrimRecipe trim) {
                    out.addProperty("type", "smithing_trim");
                    template = trim.getTemplate();
                    out.addProperty("pattern", org.bukkit.Registry.TRIM_PATTERN
                            .getKeyOrThrow(trim.getTrimPattern()).toString());
                } else {
                    out.addProperty("type", "smithing_transform");
                    template = smithing instanceof SmithingTransformRecipe t ? t.getTemplate() : null;
                }
                out.add("template", choice(template));
                out.add("base", choice(smithing.getBase()));
                out.add("addition", choice(smithing.getAddition()));
                out.addProperty("copy", smithing.willCopyDataComponents());
            }
            default -> {
                return null;
            }
        }
        out.addProperty("result", StackImpl.line(recipe.getResult()));
        return out;
    }

    /** {@code CraftServer.addRecipe}: занятый ключ — исключение, как у {@code RecipeMap}. */
    static boolean add(Recipe recipe, boolean resend) {
        java.util.Objects.requireNonNull(recipe, "recipe cannot be null");
        JsonObject json = json(recipe);
        if (json == null) {
            return false;
        }
        String reply = ask("add " + json);
        if (reply.equals("d")) {
            throw new IllegalStateException(
                    "Duplicate recipe ignored with ID " + json.get("id").getAsString());
        }
        if (reply.equals("1") && resend) {
            sync();
        }
        return reply.equals("1");
    }

    static void sync() { ask("sync"); }

    static boolean remove(NamespacedKey key) { return ask("del " + key).equals("1"); }

    static boolean has(NamespacedKey key) { return ask("has " + key).equals("1"); }

    static void clear() {
        ask("clear");
        sync();
    }

    static void reset() {
        ask("reset");
        sync();
    }

    // --- ядро → Bukkit ---

    private static RecipeChoice choice(JsonObject from, String key) {
        return from.has(key) ? choice(from.get(key)) : null;
    }

    private static RecipeChoice choice(JsonElement e) {
        if (e == null || !e.isJsonObject()) {
            return null;
        }
        JsonObject o = e.getAsJsonObject();
        if (o.has("exact")) {
            List<ItemStack> stacks = new ArrayList<>();
            o.getAsJsonArray("exact").forEach(s -> stacks.add(StackImpl.parse(s.getAsString())));
            return new RecipeChoice.ExactChoice(stacks);
        }
        List<Material> items = new ArrayList<>();
        o.getAsJsonArray("items").forEach(m -> items.add(Material.matchMaterial(m.getAsString())));
        return new RecipeChoice.MaterialChoice(items);
    }

    private static CraftingBookCategory crafting(int category) {
        return category >= 0 && category < 4 ? CraftingBookCategory.values()[category] : CraftingBookCategory.MISC;
    }

    /** Разделы книги 26.3: 4 еда печи, 5 и 7 блоки, 9 еда коптильни, 12 костёр. */
    private static CookingBookCategory cooking(int category) {
        return switch (category) {
            case 4, 9, 12 -> CookingBookCategory.FOOD;
            case 5, 7 -> CookingBookCategory.BLOCKS;
            default -> CookingBookCategory.MISC;
        };
    }

    /** {@code AbstractCookingRecipe.recipeBookCategory}: обратное к {@link #cooking}. */
    private static int category(CookingRecipe<?> recipe) {
        CookingBookCategory own = recipe.getCategory();
        return switch (recipe) {
            case BlastingRecipe b -> own == CookingBookCategory.BLOCKS ? 7 : 8;
            case SmokingRecipe s -> 9;
            case CampfireRecipe c -> 12;
            default -> own == CookingBookCategory.FOOD ? 4 : own == CookingBookCategory.BLOCKS ? 5 : 6;
        };
    }

    private static Recipe parse(String line) {
        JsonObject o = JsonParser.parseString(line).getAsJsonObject();
        NamespacedKey key = NamespacedKey.fromString(o.get("id").getAsString());
        ItemStack result = o.has("result") && !o.get("result").isJsonNull()
                ? StackImpl.parse(o.get("result").getAsString()) : null;
        String type = o.get("type").getAsString();
        String group = o.has("group") ? o.get("group").getAsString() : "";
        int category = o.has("category") && !o.get("category").isJsonNull() ? o.get("category").getAsInt() : 3;
        float xp = o.has("xp") ? o.get("xp").getAsFloat() : 0;
        int time = o.has("time") ? o.get("time").getAsInt() : 200;
        // Предмета из новой версии игры в API ещё нет: рецепт с пустым
        // результатом Bukkit не создаёт, а обход рецептов прерывать нельзя.
        if (!type.equals("smithing_trim") && (result == null || result.isEmpty())) {
            type = "";
        }
        Recipe out = switch (type) {
            case "shaped" -> {
                var r = new ShapedRecipe(key, result);
                int width = o.get("width").getAsInt();
                JsonArray cells = o.getAsJsonArray("cells");
                String[] rows = new String[cells.size() / width];
                for (int y = 0; y < rows.length; y++) {
                    StringBuilder row = new StringBuilder();
                    for (int x = 0; x < width; x++) {
                        int i = y * width + x;
                        row.append(cells.get(i).isJsonNull() ? ' ' : (char) ('a' + i));
                    }
                    rows[y] = row.toString();
                }
                r.shape(rows);
                for (int i = 0; i < cells.size(); i++) {
                    if (!cells.get(i).isJsonNull()) {
                        r.setIngredient((char) ('a' + i), choice(cells.get(i)));
                    }
                }
                r.setCategory(crafting(category));
                yield r;
            }
            case "shapeless" -> {
                var r = new ShapelessRecipe(key, result);
                o.getAsJsonArray("ingredients").forEach(c -> r.addIngredient(choice(c)));
                r.setCategory(crafting(category));
                yield r;
            }
            case "smelting" -> new FurnaceRecipe(key, result, choice(o, "input"), xp, time);
            case "blasting" -> new BlastingRecipe(key, result, choice(o, "input"), xp, time);
            case "smoking" -> new SmokingRecipe(key, result, choice(o, "input"), xp, time);
            case "campfire_cooking" -> new CampfireRecipe(key, result, choice(o, "input"), xp, time);
            case "stonecutting" -> new StonecuttingRecipe(key, result, choice(o, "input"));
            case "smithing_transform" -> new SmithingTransformRecipe(key, result, choice(o, "template"),
                    choice(o, "base"), choice(o, "addition"), o.get("copy").getAsBoolean());
            case "smithing_trim" -> new SmithingTrimRecipe(key, choice(o, "template"), choice(o, "base"),
                    choice(o, "addition"), org.bukkit.Registry.TRIM_PATTERN.get(
                            NamespacedKey.fromString(o.get("pattern").getAsString())));
            default -> new Complex(key, result);
        };
        switch (out) {
            case CraftingRecipe r -> r.setGroup(group);
            case CookingRecipe<?> r -> {
                r.setGroup(group);
                r.setCategory(cooking(category));
            }
            case StonecuttingRecipe r -> r.setGroup(group);
            default -> { }
        }
        return out;
    }

    static Recipe get(NamespacedKey key) {
        String reply = ask("get " + key);
        return reply.isEmpty() ? null : parse(reply);
    }

    /** Снимок: {@code remove} убирает рецепт с сервера, как {@code RecipeIterator}. */
    static Iterator<Recipe> iterator() {
        String all = ask("all");
        Iterator<String> lines = all.isEmpty() ? java.util.Collections.emptyIterator()
                : List.of(all.split("\n")).iterator();
        return new Iterator<>() {
            private Recipe last;

            @Override public boolean hasNext() { return lines.hasNext(); }

            @Override public Recipe next() {
                last = parse(lines.next());
                return last;
            }

            @Override public void remove() {
                if (last == null) {
                    throw new IllegalStateException();
                }
                Recipes.remove(((org.bukkit.Keyed) last).getKey());
                last = null;
            }
        };
    }

    static List<Recipe> producing(ItemStack result) {
        java.util.Objects.requireNonNull(result, "result cannot be null");
        List<Recipe> out = new ArrayList<>();
        // Разбирать все полторы тысячи незачем: имя результата видно в строке.
        String mark = "\"result\":\"" + result.getType().getKey() + " ";
        for (String line : ask("all").split("\n")) {
            if (line.contains(mark)) {
                Recipe recipe = parse(line);
                ItemStack made = recipe.getResult();
                if (made.getType() == result.getType()
                        && (result.getDurability() == -1 || made.getDurability() == result.getDurability())) {
                    out.add(recipe);
                }
            }
        }
        return out;
    }

    /** Ответ верстака на сетку: {@code id} и результат; {@code null} — рецепта нет. */
    private static String[] craft(ItemStack[] matrix) {
        ItemStack[] grid = matrix;
        if (matrix.length == 4) {
            grid = new ItemStack[] {matrix[0], matrix[1], null, matrix[2], matrix[3], null, null, null, null};
        }
        StringBuilder arg = new StringBuilder("craft ");
        for (int i = 0; i < 9; i++) {
            String line = i < grid.length ? StackImpl.line(grid[i]) : null;
            arg.append(i == 0 ? "" : "\n").append(line == null ? "-" : line);
        }
        String reply = ask(arg.toString());
        return reply.isEmpty() ? null : reply.split("\n", 2);
    }

    /** Рецепт, который сработает на сетке 2×2 или 3×3. */
    static Recipe matching(ItemStack[] matrix) {
        if (matrix == null) {
            return null;
        }
        String[] found = craft(matrix);
        return found == null ? null : get(NamespacedKey.fromString(found[0]));
    }

    static final class CraftResult implements ItemCraftResult {
        private final ItemStack result;
        private final ItemStack[] matrix = new ItemStack[9];
        private final List<ItemStack> overflow = new ArrayList<>();

        private CraftResult(ItemStack result) { this.result = result; }

        @Override public ItemStack getResult() { return result; }
        @Override public ItemStack[] getResultingMatrix() { return matrix; }
        @Override public List<ItemStack> getOverflowItems() { return overflow; }
    }

    /** {@code CraftServer.craftItemResult}: по штуке с клетки, остатки — на место или в избыток. */
    static ItemCraftResult craftResult(ItemStack[] matrix) {
        if (matrix == null || matrix.length != 9) {
            throw new IllegalArgumentException("craftingMatrix must be an array of length 9");
        }
        String[] found = craft(matrix);
        CraftResult out = new CraftResult(found == null ? ItemStack.empty() : StackImpl.parse(found[1]));
        for (int i = 0; i < 9; i++) {
            ItemStack left = matrix[i] == null ? ItemStack.empty() : matrix[i].clone();
            if (found != null && !left.isEmpty()) {
                Material rest = left.getType().getCraftingRemainingItem();
                left.setAmount(left.getAmount() - 1);
                if (rest != null) {
                    ItemStack remaining = new ItemStack(rest);
                    if (left.isEmpty()) {
                        left = remaining;
                    } else if (left.isSimilar(remaining)) {
                        left.setAmount(left.getAmount() + 1);
                    } else {
                        out.overflow.add(remaining);
                    }
                }
            }
            out.matrix[i] = left;
        }
        return out;
    }
}
