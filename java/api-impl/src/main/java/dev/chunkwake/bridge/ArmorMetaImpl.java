package dev.chunkwake.bridge;

import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.inventory.meta.ArmorMeta;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.inventory.meta.trim.ArmorTrim;
import org.bukkit.inventory.meta.trim.TrimMaterial;
import org.bukkit.inventory.meta.trim.TrimPattern;

/**
 * Конкретная мета брони: {@link ArmorMeta} и {@link Damageable} одновременно.
 *
 * <p>JDK {@code Proxy} не может реализовать оба интерфейса: их {@code clone()}
 * возвращают несовместимые типы. Обычный класс возвращает {@code ArmorMetaImpl},
 * который является подтипом обоих.
 */
class ArmorMetaImpl extends StackImpl.MetaImpl implements ArmorMeta, Damageable {
    private java.util.Set<com.destroystokyo.paper.Namespaced> destroyableKeys = java.util.Set.of();
    private java.util.Set<com.destroystokyo.paper.Namespaced> placeableKeys = java.util.Set.of();
    private java.util.Set<Material> canDestroy = java.util.Set.of();
    private java.util.Set<Material> canPlaceOn = java.util.Set.of();
    private int version;
    private Integer maxDamage;

    ArmorMetaImpl(StackImpl.Data data, Material type) {
        super(data, type, true);
    }

    @Override
    public java.util.Set<com.destroystokyo.paper.Namespaced> getDestroyableKeys() {
        return destroyableKeys;
    }

    @Override
    public void setDestroyableKeys(
            java.util.Collection<com.destroystokyo.paper.Namespaced> keys) {
        destroyableKeys = keys == null ? java.util.Set.of() : java.util.Set.copyOf(keys);
    }

    @Override
    public boolean hasDestroyableKeys() {
        return !destroyableKeys.isEmpty();
    }

    @Override
    public java.util.Set<com.destroystokyo.paper.Namespaced> getPlaceableKeys() {
        return placeableKeys;
    }

    @Override
    public void setPlaceableKeys(
            java.util.Collection<com.destroystokyo.paper.Namespaced> keys) {
        placeableKeys = keys == null ? java.util.Set.of() : java.util.Set.copyOf(keys);
    }

    @Override
    public boolean hasPlaceableKeys() {
        return !placeableKeys.isEmpty();
    }

    @Override
    public java.util.Set<Material> getCanDestroy() {
        return canDestroy;
    }

    @Override
    public void setCanDestroy(java.util.Set<Material> materials) {
        canDestroy = materials == null ? java.util.Set.of() : java.util.Set.copyOf(materials);
    }

    @Override
    public java.util.Set<Material> getCanPlaceOn() {
        return canPlaceOn;
    }

    @Override
    public void setCanPlaceOn(java.util.Set<Material> materials) {
        canPlaceOn = materials == null ? java.util.Set.of() : java.util.Set.copyOf(materials);
    }

    @Override
    public void setVersion(int version) {
        this.version = version;
    }

    @Override
    public org.bukkit.inventory.meta.tags.CustomItemTagContainer getCustomTagContainer() {
        return Stub.of(org.bukkit.inventory.meta.tags.CustomItemTagContainer.class, new Object());
    }

    @Override
    public String getAsComponentString() {
        String json = data.json();
        return json == null ? "{}" : json;
    }

    @Override
    public String getAsString() {
        return getAsComponentString();
    }

    @Override
    public void setJukeboxPlayable(
            org.bukkit.inventory.meta.components.JukeboxPlayableComponent component) {
    }

    @Override
    public boolean hasJukeboxPlayable() {
        return false;
    }

    @Override
    public org.bukkit.inventory.meta.components.JukeboxPlayableComponent getJukeboxPlayable() {
        return null;
    }

    @Override
    public void setEquippable(
            org.bukkit.inventory.meta.components.EquippableComponent component) {
    }

    @Override
    public boolean hasEquippable() {
        return false;
    }

    @Override
    public org.bukkit.inventory.meta.components.EquippableComponent getEquippable() {
        return null;
    }

    @Override
    public void setTool(org.bukkit.inventory.meta.components.ToolComponent component) {
    }

    @Override
    public boolean hasTool() {
        return false;
    }

    @Override
    public org.bukkit.inventory.meta.components.ToolComponent getTool() {
        return null;
    }

    @Override
    public void setFood(org.bukkit.inventory.meta.components.FoodComponent component) {
    }

    @Override
    public boolean hasFood() {
        return false;
    }

    @Override
    public org.bukkit.inventory.meta.components.FoodComponent getFood() {
        return null;
    }

    @Override public boolean hasEnchantable() { return false; }
    @Override public int getEnchantable() { return 0; }
    @Override public void setEnchantable(Integer value) {}
    @Override public boolean isGlider() { return false; }
    @Override public void setGlider(boolean value) {}
    @Override public boolean isFireResistant() { return false; }
    @Override public void setFireResistant(boolean value) {}
    @Override public boolean hasDamageResistant() { return false; }
    @Override public org.bukkit.Tag<org.bukkit.damage.DamageType> getDamageResistant() { return null; }
    @Override public void setDamageResistant(
            org.bukkit.Tag<org.bukkit.damage.DamageType> value) {}
    @Override public io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.damage.DamageType>
            getDamageResistantTypes() { return null; }
    @Override public void setDamageResistantTypes(
            io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.damage.DamageType> value) {}
    @Override public boolean hasMaxStackSize() { return false; }
    @Override public int getMaxStackSize() { return 64; }
    @Override public void setMaxStackSize(Integer value) {}
    @Override public boolean hasRarity() { return false; }
    @Override public org.bukkit.inventory.ItemRarity getRarity() { return null; }
    @Override public void setRarity(org.bukkit.inventory.ItemRarity value) {}
    @Override public boolean hasUseRemainder() { return false; }
    @Override public org.bukkit.inventory.ItemStack getUseRemainder() { return null; }
    @Override public void setUseRemainder(org.bukkit.inventory.ItemStack value) {}
    @Override public boolean hasUseCooldown() { return false; }
    @Override public org.bukkit.inventory.meta.components.UseCooldownComponent
            getUseCooldown() { return null; }
    @Override public void setUseCooldown(
            org.bukkit.inventory.meta.components.UseCooldownComponent value) {}

    @Override public net.md_5.bungee.api.chat.BaseComponent[] getDisplayNameComponent() {
        return null;
    }
    @Override public void setDisplayNameComponent(
            net.md_5.bungee.api.chat.BaseComponent[] components) {}
    @Override public java.util.List<net.md_5.bungee.api.chat.BaseComponent[]>
            getLoreComponents() { return null; }
    @Override public void setLoreComponents(
            java.util.List<net.md_5.bungee.api.chat.BaseComponent[]> components) {}

    @Override public boolean hasLocalizedName() { return false; }
    @Override public String getLocalizedName() { return null; }
    @Override public void setLocalizedName(String name) {}

    @Override public java.util.Map<String, Object> serialize() {
        return new java.util.LinkedHashMap<>();
    }

    @Override public boolean hasMaxDamage() { return maxDamage != null; }
    @Override public int getMaxDamage() { return maxDamage == null ? 0 : maxDamage; }
    @Override public void setMaxDamage(Integer value) { maxDamage = value; }

    @Override
    public void setAttributeModifiers(
            com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                    org.bukkit.attribute.AttributeModifier> modifiers) {
        data.attributeModifiers.clear();
        if (modifiers == null) {
            return;
        }
        for (var entry : modifiers.entries()) {
            data.attributeModifiers.add(new StackImpl.Data.AttrData(
                    entry.getKey().getKey().toString(),
                    entry.getValue().getName(),
                    entry.getValue().getAmount(),
                    switch (entry.getValue().getOperation()) {
                        case ADD_NUMBER -> "add_value";
                        case ADD_SCALAR -> "add_multiplied_base";
                        case MULTIPLY_SCALAR_1 -> "add_multiplied_total";
                    },
                    entry.getValue().getSlotGroup() == null
                            ? "any"
                            : entry.getValue().getSlotGroup().toString()
                                    .toLowerCase(java.util.Locale.ROOT)));
        }
    }

    @Override
    public ArmorMetaImpl clone() {
        return new ArmorMetaImpl(data.copy(), type);
    }

    @Override
    public boolean hasTrim() {
        return data.trimMaterial != null && data.trimPattern != null;
    }

    @Override
    public ArmorTrim getTrim() {
        if (!hasTrim()) {
            return null;
        }
        NamespacedKey materialKey = NamespacedKey.fromString(data.trimMaterial);
        NamespacedKey patternKey = NamespacedKey.fromString(data.trimPattern);
        if (materialKey == null || patternKey == null) {
            return null;
        }
        TrimMaterial material = Registry.TRIM_MATERIAL.get(materialKey);
        TrimPattern pattern = Registry.TRIM_PATTERN.get(patternKey);
        return material == null || pattern == null ? null : new ArmorTrim(material, pattern);
    }

    @Override
    public void setTrim(ArmorTrim trim) {
        data.trimMaterial = trim == null ? null : trim.getMaterial().getKey().toString();
        data.trimPattern = trim == null ? null : trim.getPattern().getKey().toString();
    }
}
