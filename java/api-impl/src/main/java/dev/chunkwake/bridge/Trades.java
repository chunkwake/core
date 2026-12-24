package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Bukkit;
import org.bukkit.entity.AbstractVillager;
import org.bukkit.entity.HumanEntity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;

/** Сделки жителей: {@code MerchantRecipe} ↔ строки событий и NBT {@code Offers}. */
final class Trades {
    private Trades() { }

    /**
     * Четыре строки сделки: `uses maxUses xp множитель спрос скидка опыт(1|0)
     * безСкидок(1|0)`, первая цена, вторая или `-`, товар.
     */
    static MerchantRecipe recipe(EventTable.Ctx c, int line) {
        return recipe(new String[] {c.line(line), c.line(line + 1), c.line(line + 2), c.line(line + 3)}, 0);
    }

    private static ItemStack stack(String line) {
        return line.isEmpty() || line.equals("-") ? ItemStack.empty() : StackImpl.parse(line);
    }

    static MerchantRecipe recipe(String[] lines, int at) {
        String[] m = lines[at].trim().split(" ");
        MerchantRecipe r = new MerchantRecipe(stack(lines[at + 3]), Integer.parseInt(m[0]), Integer.parseInt(m[1]),
                m[6].equals("1"), Integer.parseInt(m[2]), Float.parseFloat(m[3]), Integer.parseInt(m[4]),
                Integer.parseInt(m[5]), m[7].equals("1"));
        r.addIngredient(stack(lines[at + 1]));
        ItemStack second = stack(lines[at + 2]);
        if (!second.isEmpty()) {
            r.addIngredient(second);
        }
        return r;
    }

    static String lines(MerchantRecipe r) {
        List<ItemStack> buy = r.getIngredients();
        return r.getUses() + " " + r.getMaxUses() + " " + r.getVillagerExperience() + " " + r.getPriceMultiplier()
                + " " + r.getDemand() + " " + r.getSpecialPrice() + " " + (r.hasExperienceReward() ? 1 : 0)
                + " " + (r.shouldIgnoreDiscounts() ? 1 : 0) + "\n" + EventTable.line(buy.get(0)) + "\n"
                + (buy.size() > 1 && !buy.get(1).isEmpty() ? EventTable.line(buy.get(1)) : "-") + "\n"
                + EventTable.line(r.getResult());
    }

    /** {@code Merchant} жителя и странствующего торговца над {@code Offers}. */
    static final class MerchantFacet extends Facet {
        MerchantFacet(Ctx c) { super(c); }

        private static ItemStack cost(Object v) {
            return v instanceof Map<?, ?> m && m.get("id") instanceof String id
                    ? StackImpl.parse(id + " " + (m.get("count") instanceof Number n ? n.intValue() : 1)) : null;
        }

        private static Map<String, Object> cost(ItemStack s) {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("id", s.getType().getKey().toString());
            out.put("count", s.getAmount());
            return out;
        }

        @SuppressWarnings("unchecked")
        public List<MerchantRecipe> getRecipes() {
            List<MerchantRecipe> out = new ArrayList<>();
            if (!(nbt.compound("Offers").get("Recipes") instanceof List<?> list)) {
                return List.of();
            }
            for (Object o : list) {
                Map<String, Object> t = (Map<String, Object>) o;
                MerchantRecipe r = new MerchantRecipe(TileNbt.item(t.get("sell")), (int) EntityNbt.num(t, "uses", 0),
                        (int) EntityNbt.num(t, "maxUses", 4), EntityNbt.num(t, "rewardExp", 1) != 0,
                        (int) EntityNbt.num(t, "xp", 1), (float) EntityNbt.num(t, "priceMultiplier", 0),
                        (int) EntityNbt.num(t, "demand", 0), (int) EntityNbt.num(t, "specialPrice", 0),
                        EntityNbt.num(t, "Paper.IgnoreDiscounts", 0) != 0);
                r.addIngredient(cost(t.get("buy")));
                ItemStack second = cost(t.get("buyB"));
                if (second != null) {
                    r.addIngredient(second);
                }
                out.add(r);
            }
            return java.util.Collections.unmodifiableList(out);
        }

        public void setRecipes(List<MerchantRecipe> recipes) {
            List<Object> out = new ArrayList<>();
            for (MerchantRecipe r : recipes) {
                List<ItemStack> buy = r.getIngredients();
                if (buy.isEmpty()) {
                    throw new IllegalStateException("No offered ingredients");
                }
                Map<String, Object> t = new LinkedHashMap<>();
                t.put("buy", cost(buy.get(0)));
                if (buy.size() > 1 && !buy.get(1).isEmpty()) {
                    t.put("buyB", cost(buy.get(1)));
                }
                t.put("sell", TileNbt.item(r.getResult()));
                t.put("uses", r.getUses());
                t.put("maxUses", r.getMaxUses());
                t.put("rewardExp", (byte) (r.hasExperienceReward() ? 1 : 0));
                t.put("xp", r.getVillagerExperience());
                t.put("priceMultiplier", r.getPriceMultiplier());
                t.put("demand", r.getDemand());
                t.put("specialPrice", r.getSpecialPrice());
                t.put("Paper.IgnoreDiscounts", (byte) (r.shouldIgnoreDiscounts() ? 1 : 0));
                out.add(t);
            }
            nbt.write("Offers", Map.of("Recipes", out));
        }

        public MerchantRecipe getRecipe(int i) { return getRecipes().get(i); }

        public void setRecipe(int i, MerchantRecipe recipe) {
            List<MerchantRecipe> all = new ArrayList<>(getRecipes());
            all.set(i, recipe);
            setRecipes(all);
        }

        public int getRecipeCount() { return getRecipes().size(); }
        public HumanEntity getTrader() {
            var id = nbt.uuid("cw.trader");
            return id == null ? null : Bukkit.getPlayer(id);
        }
        public boolean isTrading() { return getTrader() != null; }
        public void resetOffers() { nbt.write("cw.reset_offers", 1); }
    }

    static AbstractVillager villager(EventTable.Ctx c, int field) {
        return c.entity(field) instanceof AbstractVillager v ? v : null;
    }
}
