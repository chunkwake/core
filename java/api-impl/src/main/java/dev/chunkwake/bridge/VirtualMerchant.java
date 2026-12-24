package dev.chunkwake.bridge;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import org.bukkit.entity.HumanEntity;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.MerchantRecipe;

/** Торговец без сущности ({@code Server.createMerchant}): сделки держит Rust. */
final class VirtualMerchant {
    private static final Map<Integer, WeakReference<VirtualMerchant>> BY_ID = new ConcurrentHashMap<>();
    private static final java.lang.ref.Cleaner CLEANER = java.lang.ref.Cleaner.create();

    final Merchant api = Stub.of(Merchant.class, this);
    final int id;
    final Component title;

    private VirtualMerchant(int id, Component title) {
        this.id = id;
        this.title = title;
    }

    static VirtualMerchant create(Component title) {
        int id = Integer.parseInt(Bridge.world("merchant new").trim());
        VirtualMerchant m = new VirtualMerchant(id,
                title == null ? Component.translatable("entity.minecraft.villager") : title);
        BY_ID.put(id, new WeakReference<>(m));
        CLEANER.register(m, () -> {
            BY_ID.remove(id);
            Bridge.world("merchant free " + id);
        });
        return m;
    }

    static Merchant byId(int id) {
        WeakReference<VirtualMerchant> ref = BY_ID.get(id);
        VirtualMerchant m = ref == null ? null : ref.get();
        return m == null ? null : m.api;
    }

    private String[] ask() { return Bridge.world("merchant get " + id).split("\n", -1); }

    public List<MerchantRecipe> getRecipes() {
        String[] lines = ask();
        List<MerchantRecipe> out = new ArrayList<>();
        for (int i = 1; i + 3 < lines.length; i += 4) {
            out.add(Trades.recipe(lines, i));
        }
        return java.util.Collections.unmodifiableList(out);
    }

    public void setRecipes(List<MerchantRecipe> recipes) {
        StringBuilder all = new StringBuilder("merchant set ").append(id);
        for (MerchantRecipe r : recipes) {
            if (r.getIngredients().isEmpty()) {
                throw new IllegalStateException("No offered ingredients");
            }
            all.append('\n').append(Trades.lines(r));
        }
        Bridge.world(all.toString());
    }

    public MerchantRecipe getRecipe(int i) { return getRecipes().get(i); }

    public void setRecipe(int i, MerchantRecipe recipe) {
        List<MerchantRecipe> all = new ArrayList<>(getRecipes());
        all.set(i, recipe);
        setRecipes(all);
    }

    public int getRecipeCount() { return getRecipes().size(); }

    public HumanEntity getTrader() {
        String who = ask()[0];
        return who.isEmpty() || who.equals("-") ? null : org.bukkit.Bukkit.getPlayer(java.util.UUID.fromString(who));
    }

    public boolean isTrading() { return getTrader() != null; }
}
