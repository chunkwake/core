package net.minecraft.world.item;

/**
 * Минимальный, но рабочий NMS {@code ItemStack}: хранит id предмета и
 * количество. Используется ProtocolLib для создания «пустого» стека и
 * конвертации Bukkit-предметов.
 */
public class ItemStack implements net.minecraft.core.component.DataComponentHolder, ItemInstance {
    public String item;
    public int count;
    /** Числовой id предмета из пакета (для перекодирования). */
    public int rawId = -1;
    /** Исходные байты патча компонентов (сохраняются при правке count). */
    public byte[] patch = new byte[0];
    /**
     * Компоненты предмета в сериализованном виде (`id count [json]` из
     * {@code StackImpl.line}). Нужны, чтобы {@code ItemStack.CODEC}
     * переносил display name/lore/PDC, а не только id+count: nightcore
     * проверяет round-trip через {@code ItemStack.isSimilar}.
     */
    public String meta = "";
    /** NBT в терминах старого API (DeluxeMenus: {@code u()}/{@code v()}/{@code c()}). */
    private net.minecraft.nbt.NBTTagCompound legacyTag;
    /** Компоненты предмета (как ванильный {@code ItemStack.components}). */
    public net.minecraft.core.component.PatchedDataComponentMap components =
            new net.minecraft.core.component.PatchedDataComponentMap(null);

    public static final ItemStack EMPTY = new ItemStack("minecraft:air", 0);
    public static final net.minecraft.network.codec.StreamCodec<Object> OPTIONAL_STREAM_CODEC =
            net.minecraft.network.codec.StreamCodec.unit(java.util.Optional.empty());
    public static final net.minecraft.network.codec.StreamCodec<Object>
            OPTIONAL_UNTRUSTED_STREAM_CODEC =
            net.minecraft.network.codec.StreamCodec.unit(java.util.Optional.empty());
    public static final net.minecraft.network.codec.StreamCodec<Object> STREAM_CODEC =
            net.minecraft.network.codec.SimpleStreamCodec.INSTANCE;

    /**
     * {@code ItemStack.CODEC}: ванильный формат {@code {id, count, components}}.
     * Компоненты (имя, лор, чары, {@code custom_data}) переносятся между
     * Bukkit-метой, NMS-компонентами и NBT-API; legacy-поля {@code Count},
     * {@code tag} и старый ключ {@code meta} читаются для совместимости.
     */
    public static final com.mojang.serialization.Codec<ItemStack> CODEC =
            new com.mojang.serialization.Codec<>() {
                @Override
                @SuppressWarnings("unchecked")
                public <T> com.mojang.serialization.DataResult<T> encode(
                        ItemStack input, com.mojang.serialization.DynamicOps<T> ops, T prefix) {
                    net.minecraft.nbt.CompoundTag tag = new net.minecraft.nbt.CompoundTag();
                    tag.putString("id", input.getItemId());
                    tag.putInt("count", input.getCount());
                    net.minecraft.nbt.CompoundTag components =
                            dev.chunkwake.bridge.ItemBridge.componentsFromMeta(input.meta);
                    net.minecraft.world.item.component.CustomData custom =
                            input.get(net.minecraft.core.component.DataComponents.CUSTOM_DATA);
                    if (custom != null && !custom.isEmpty()) {
                        components.put("minecraft:custom_data", custom.copyTag());
                    }
                    if (!components.isEmpty()) {
                        tag.put("components", components);
                    }
                    return com.mojang.serialization.DataResult.success((T) tag);
                }

                @Override
                public <T> com.mojang.serialization.DataResult<
                        com.mojang.datafixers.util.Pair<ItemStack, T>> decode(
                        com.mojang.serialization.DynamicOps<T> ops, T input) {
                    if (input instanceof net.minecraft.nbt.CompoundTag tag) {
                        String rawId = tag.getStringOr("id", "");
                        if (rawId.isEmpty()) {
                            return com.mojang.serialization.DataResult.error(
                                    () -> "No element id in the map");
                        }
                        int count = tag.getIntOr("count", 0);
                        if (count <= 0) {
                            count = tag.getIntOr("Count", 1);
                        }
                        count = Math.max(count, 1);
                        net.minecraft.nbt.CompoundTag components =
                                tag.get("components") instanceof net.minecraft.nbt.CompoundTag c
                                        ? c : null;
                        net.minecraft.nbt.CompoundTag legacy =
                                tag.get("tag") instanceof net.minecraft.nbt.CompoundTag t
                                        ? t : null;
                        String meta;
                        if (components != null || legacy != null || tag.contains("Count")) {
                            meta = dev.chunkwake.bridge.ItemBridge.lineFromComponents(
                                    rawId, count, components, legacy);
                        } else {
                            String fallback = tag.getStringOr("meta", "");
                            if (!fallback.isEmpty()) {
                                meta = decodeLegacyMeta(fallback);
                            } else {
                                String id = rawId.indexOf(':') >= 0
                                        ? rawId : "minecraft:" + rawId;
                                meta = id + " " + count;
                            }
                        }
                        String normalized = rawId.indexOf(':') >= 0 ? rawId : "minecraft:" + rawId;
                        ItemStack stack = new ItemStack(normalized, count);
                        stack.meta = meta == null ? "" : meta;
                        if (components != null) {
                            applyNmsComponents(stack, components);
                        }
                        return com.mojang.serialization.DataResult.success(
                                com.mojang.datafixers.util.Pair.of(stack, input));
                    }
                    return com.mojang.serialization.DataResult.error(
                            () -> "ItemStack tag must be a compound");
                }

                private static String decodeLegacyMeta(String value) {
                    if (value.startsWith("minecraft:") || value.indexOf(' ') >= 0) {
                        return value;
                    }
                    try {
                        return new String(java.util.Base64.getUrlDecoder().decode(value),
                                java.nio.charset.StandardCharsets.UTF_8);
                    } catch (IllegalArgumentException ignored) {
                        return value;
                    }
                }

                private static void applyNmsComponents(ItemStack stack,
                        net.minecraft.nbt.CompoundTag components) {
                    if (components.get("minecraft:custom_data")
                            instanceof net.minecraft.nbt.CompoundTag custom) {
                        stack.set(net.minecraft.core.component.DataComponents.CUSTOM_DATA,
                                net.minecraft.world.item.component.CustomData.of(custom));
                    }
                }
            };

    public ItemStack() {
        this("minecraft:air", 0);
    }

    public ItemStack(net.minecraft.world.level.ItemLike item, int count) {
        this(item == null ? null : item.asItem(), count);
    }

    public ItemStack(Item item, int count) {
        this(item == null ? "minecraft:air" : item.getId(), count);
    }

    public ItemStack(String item, int count) {
        this.item = item == null ? "minecraft:air" : item;
        this.count = count;
    }

    public boolean isEmpty() {
        return this.count <= 0 || "minecraft:air".equals(this.item);
    }

    @Override
    public int count() {
        return getCount();
    }

    @Override
    public net.minecraft.core.Holder<Item> typeHolder() {
        return null;
    }

    public int getCount() {
        return this.count;
    }

    public void setCount(int count) {
        this.count = count;
    }

    public String getItemId() {
        return this.item;
    }

    public Item getItem() {
        return new Item(this.item);
    }

    /**
     * Старый {@code ItemStack.hasTag()}: DeluxeMenus ищет метод по имени
     * {@code u} (его таблица версий для 26.3 выбирает «обфусцированные»).
     */
    public boolean u() {
        return this.legacyTag != null && !this.legacyTag.getAllKeys().isEmpty();
    }

    /** Старый {@code ItemStack.getTag()}. */
    public net.minecraft.nbt.NBTTagCompound v() {
        return this.legacyTag;
    }

    /** Старый {@code ItemStack.setTag(NBTTagCompound)}. */
    public void c(net.minecraft.nbt.NBTTagCompound tag) {
        this.legacyTag = tag;
    }

    public void hurtAndBreak(int amount, net.minecraft.server.level.ServerLevel level,
            net.minecraft.world.entity.LivingEntity entity,
            java.util.function.Consumer<ItemStack> onBreak) {
    }

    public void hurtAndBreak(int amount, net.minecraft.world.entity.LivingEntity entity,
            net.minecraft.world.InteractionHand hand) {
    }

    public void hurtAndBreak(int amount, net.minecraft.world.entity.LivingEntity entity,
            net.minecraft.world.entity.EquipmentSlot slot) {
    }

    public void grow(int amount) {
        this.setCount(this.getCount() + amount);
    }

    public void shrink(int amount) {
        this.setCount(Math.max(0, this.getCount() - amount));
    }

    public ItemStack copyWithCount(int count) {
        ItemStack copy = copy();
        copy.setCount(count);
        return copy;
    }

    public ItemStack transmuteCopy(net.minecraft.world.level.ItemLike item, int count) {
        return new ItemStack(item, count);
    }

    public boolean is(net.minecraft.world.item.Item item) {
        return this.getItem() == item;
    }

    private net.minecraft.nbt.CompoundTag modernTag;

    public net.minecraft.nbt.CompoundTag getTag() {
        net.minecraft.world.item.component.CustomData custom =
                this.get(net.minecraft.core.component.DataComponents.CUSTOM_DATA);
        return custom == null ? null : custom.copyTag();
    }

    public void setTag(net.minecraft.nbt.CompoundTag tag) {
        this.modernTag = tag;
        if (tag == null || tag.isEmpty()) {
            this.remove(net.minecraft.core.component.DataComponents.CUSTOM_DATA);
        } else {
            this.set(net.minecraft.core.component.DataComponents.CUSTOM_DATA,
                    net.minecraft.world.item.component.CustomData.of(tag));
        }
    }

    public net.minecraft.nbt.CompoundTag getOrCreateTag() {
        net.minecraft.nbt.CompoundTag tag = getTag();
        if (tag == null) {
            tag = new net.minecraft.nbt.CompoundTag();
            setTag(tag);
        }
        return tag;
    }

    public void save(net.minecraft.nbt.CompoundTag tag) {
        if (tag != null) {
            net.minecraft.nbt.CompoundTag own = getTag();
            if (own != null) {
                tag.merge(own);
            }
        }
    }

    public boolean hasNonDefault(net.minecraft.core.component.DataComponentType<?> type) {
        return this.get(type) != null;
    }

    public net.minecraft.core.component.DataComponentPatch getComponentsPatch() {
        return new net.minecraft.core.component.DataComponentPatch();
    }

    public void setComponents(net.minecraft.core.component.DataComponentPatch patch) {
    }

    public boolean isCorrectToolForDrops(net.minecraft.world.level.block.state.BlockState state) {
        return false;
    }

    public boolean canBreakBlockInAdventureMode(net.minecraft.world.level.block.state.pattern.BlockInWorld state) {
        return true;
    }

    public boolean canPlaceOnBlockInAdventureMode(net.minecraft.world.level.block.state.pattern.BlockInWorld state) {
        return true;
    }

    public boolean hasAdventureModeBreakTagForBlock(net.minecraft.core.HolderSet<net.minecraft.world.level.block.Block> set,
            net.minecraft.world.level.block.state.BlockState state) {
        return false;
    }

    public boolean hasAdventureModePlaceTagForBlock(net.minecraft.core.HolderSet<net.minecraft.world.level.block.Block> set,
            net.minecraft.world.level.block.state.BlockState state) {
        return false;
    }

    public static net.minecraft.network.codec.StreamCodec<?> validatedStreamCodec(
            net.minecraft.network.codec.StreamCodec<?> codec) {
        return codec;
    }

    public static boolean isSameItemSameTags(ItemStack first, ItemStack second) {
        if (first == null || second == null) {
            return first == second;
        }
        return first.is(second.getItem())
                && java.util.Objects.equals(first.getTag(), second.getTag());
    }

    public static boolean isSameItemSameComponents(ItemStack first, ItemStack second) {
        return isSameItemSameTags(first, second);
    }

    public boolean isValidRepairItem(ItemStack repair) {
        return false;
    }

    public static int hashItemAndComponents(ItemStack stack) {
        return stack == null ? 0 : java.util.Objects.hash(stack.getItem(), stack.getTag());
    }

    public ItemStack copy() {
        ItemStack copy = new ItemStack(this.item, this.count);
        copy.rawId = this.rawId;
        copy.patch = this.patch == null ? new byte[0] : this.patch.clone();
        copy.meta = this.meta;
        copy.legacyTag = this.legacyTag;
        copy.modernTag = this.modernTag == null ? null : this.modernTag.copy();
        copy.components = this.components.copy();
        return copy;
    }

    @Override
    public String toString() {
        return this.item + " x " + this.count;
    }

    /** DataComponent-API: значения хранятся в {@code components}. */
    public <T> T get(net.minecraft.core.component.DataComponentType<? extends T> type) {
        return type == null ? null : this.components.get(type);
    }

    public <T> T getOrDefault(net.minecraft.core.component.DataComponentType<? extends T> type, T fallback) {
        T value = this.get(type);
        return value == null ? fallback : value;
    }

    public <T> void set(net.minecraft.core.component.DataComponentType<T> type, T value) {
        if (type == null) {
            return;
        }
        if (value == null) {
            this.components.remove(type);
        } else {
            this.components.set(type, value);
        }
    }

    /** {@code ItemStack.remove(DataComponentType)} (CraftEngine). */
    public <T> T remove(net.minecraft.core.component.DataComponentType<? extends T> type) {
        return type == null ? null : this.components.remove(type);
    }

    public void applyComponents(net.minecraft.core.component.DataComponentPatch patch) {
    }

    /** Paper 26.x: {@code applyComponentsAndValidate(patch)} (ItemJoin). */
    public void applyComponentsAndValidate(net.minecraft.core.component.DataComponentPatch patch) {
        applyComponents(patch);
    }
}
