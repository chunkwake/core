package dev.chunkwake.bridge;

import com.destroystokyo.paper.ClientOption;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ThreadLocalRandom;
import java.util.function.Consumer;
import net.kyori.adventure.bossbar.BossBar;
import net.kyori.adventure.identity.Identity;
import net.kyori.adventure.inventory.Book;
import net.kyori.adventure.permission.PermissionChecker;
import net.kyori.adventure.pointer.Pointers;
import net.kyori.adventure.resource.ResourcePackInfo;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import org.bukkit.Bukkit;
import org.bukkit.Input;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ConversationAbandonedEvent;
import org.bukkit.conversations.ManuallyAbandonedConversationCanceller;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MainHand;
import org.bukkit.inventory.PlayerInventory;
import org.bukkit.inventory.meta.BookMeta;
import org.bukkit.util.Vector;

/**
 * Игрок как {@code Audience}, собеседник и сущность: книги, полосы босса,
 * разговоры, выброс предметов и то, что общее у него с прочими сущностями.
 */
public abstract class PlayerMore extends PlayerSettings implements EntityExtras, LivingExtras {
    final Conversations conversations = new Conversations();

    public Entity me() { return player(); }

    public LivingEntity living() { return player(); }

    /** Общие поля {@code Entity} (имя, тишина, тяжесть) хранятся так же, как у мобов. */
    private EntityFacet shared() {
        WorldImpl world = WorldImpl.of(player().getWorld());
        return new EntityFacet(new Facet.Ctx(world, player().getEntityId(), this::player));
    }

    // --- мелочи Entity и HumanEntity ---

    @SuppressWarnings("deprecation")
    public org.bukkit.entity.EntityCategory getCategory() { return org.bukkit.entity.EntityCategory.NONE; }
    public ItemStack getWeapon() { return player().getInventory().getItemInMainHand(); }
    public Location getOrigin() { return null; }
    public boolean isMarkedInvulnerable() { return false; }
    public float getAirDrag() { return 0.91F; }
    public float getHurtDirection() { return 0; }
    /** {@code CraftPlayer}: игрока не копируют и не снимают. */
    public org.bukkit.entity.EntitySnapshot createSnapshot() { return null; }
    public String getAsString() { return null; }
    public Entity copy() { throw new UnsupportedOperationException("Cannot copy a player"); }
    public Entity copy(Location to) { return copy(); }
    public boolean spawnAt(Location at, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason) {
        return false;
    }
    public void setPersistent(boolean persistent) { }
    public java.util.Collection<org.bukkit.entity.EnderPearl> getEnderPearls() {
        Entity self = player();
        return player().getWorld().getEntitiesByClass(org.bukkit.entity.EnderPearl.class).stream()
                .filter(p -> self.equals(p.getShooter())).toList();
    }
    /** {@code FoodData}: обычные сроки; их смена на сервере не действует. */
    private volatile int saturatedRegenRate = 10;
    private volatile int unsaturatedRegenRate = 80;
    private volatile int starvationRate = 80;
    private volatile int maximumAir = 300;
    private volatile int maximumNoDamageTicks = 20;
    private volatile boolean freezeLocked;
    private volatile boolean canPickupItems = true;
    private volatile boolean visualFire;
    private volatile boolean fixedPose;

    public int getSaturatedRegenRate() { return saturatedRegenRate; }
    public int getUnsaturatedRegenRate() { return unsaturatedRegenRate; }
    public int getStarvationRate() { return starvationRate; }

    private void change(String name, long value) { control("var " + name + " " + value); }

    public void setSaturatedRegenRate(int ticks) { change("satrate", saturatedRegenRate = ticks); }
    public void setUnsaturatedRegenRate(int ticks) { change("unsatrate", unsaturatedRegenRate = ticks); }
    public void setStarvationRate(int ticks) { change("starverate", starvationRate = ticks); }

    public int getMaximumAir() { return maximumAir; }
    public void setMaximumAir(int ticks) { change("maxair", maximumAir = ticks); }
    public int getMaximumNoDamageTicks() { return maximumNoDamageTicks; }
    public void setMaximumNoDamageTicks(int ticks) { change("maxnodamage", maximumNoDamageTicks = ticks); }

    public boolean isFreezeTickingLocked() { return freezeLocked; }
    public void lockFreezeTicks(boolean locked) {
        freezeLocked = locked;
        change("freezelock", locked ? 1 : 0);
    }

    public boolean getCanPickupItems() { return canPickupItems; }
    public void setCanPickupItems(boolean pickup) {
        canPickupItems = pickup;
        change("nopickup", pickup ? 0 : 1);
    }

    public boolean isVisualFire() { return visualFire; }
    public TriState getVisualFire() { return visualFire ? TriState.TRUE : TriState.NOT_SET; }
    public void setVisualFire(boolean fire) {
        visualFire = fire;
        change("visualfire", fire ? 1 : 0);
    }
    public void setVisualFire(TriState fire) {
        setVisualFire(java.util.Objects.requireNonNull(fire, "fire cannot be null") == TriState.TRUE);
    }

    public void setSwimming(boolean swimming) { change("swimming", swimming ? 1 : 0); }
    public void setRiptiding(boolean riptiding) { change("riptiding", riptiding ? 1 : 0); }

    /** Без {@code fixed} поза пересчитывается в том же тике, как у {@code Player}. */
    public void setPose(org.bukkit.entity.Pose pose, boolean fixed) {
        if (pose == null) {
            throw new IllegalArgumentException("Pose cannot be null");
        }
        fixedPose = fixed;
        change("pose", fixed ? pose.ordinal() : -1);
    }
    public boolean hasFixedPose() { return fixedPose; }
    public void unsetFixedPose() {
        fixedPose = false;
        change("pose", -1);
    }

    // --- использование предмета ---

    public void clearActiveItem() { change("clearuse", 1); }
    public void completeUsingActiveItem() {
        if (player().hasActiveItem()) {
            change("useremaining", 0);
        }
    }
    public void setActiveItemRemainingTime(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("ticks must be >= 0");
        }
        if (!player().hasActiveItem()) {
            return;
        }
        if (ticks > player().getActiveItemUsedTime() + player().getActiveItemRemainingTime()) {
            throw new IllegalArgumentException("ticks must be <= item use duration");
        }
        change("useremaining", ticks);
    }
    @SuppressWarnings("deprecation")
    public void setItemInUseTicks(int ticks) { setActiveItemRemainingTime(ticks); }

    // --- удаление, убийца ---

    public io.papermc.paper.entity.RemovalReason getRemovalReason() {
        return player().isOnline() ? null : io.papermc.paper.entity.RemovalReason.UNLOADED_WITH_PLAYER;
    }
    public org.bukkit.event.entity.EntityRemoveEvent.Cause getRemoveEventCause() {
        return player().isOnline() ? null : org.bukkit.event.entity.EntityRemoveEvent.Cause.PLAYER_QUIT;
    }
    public void setKiller(org.bukkit.entity.Player killer) {
        askEntity("setkiller " + (killer == null ? "-" : killer.getUniqueId().toString()));
    }

    // --- прочее Player и HumanEntity ---

    public int getEnchantmentSeed() { return state().num(34, 0); }
    public void setEnchantmentSeed(int seed) { control("enchseed " + seed); }

    public boolean sleep(Location location, boolean force) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (location.getWorld() == null) {
            throw new IllegalArgumentException("Location needs to be in a world");
        }
        if (!location.getWorld().equals(player().getWorld())) {
            throw new IllegalArgumentException("Cannot sleep across worlds");
        }
        int x = location.getBlockX();
        int y = location.getBlockY();
        int z = location.getBlockZ();
        if (!askEntity("sleep " + x + " " + y + " " + z + " " + (force ? 1 : 0)).equals("1")) {
            return false;
        }
        Location at = player().getLocation();
        player().teleport(new Location(location.getWorld(), x + 0.5, y + 0.5625, z + 0.5,
                at.getYaw(), at.getPitch()));
        return true;
    }

    public int getExpCooldown() {
        long ready = Long.parseLong(state().more(33, "0"));
        return (int) Math.max(0, ready - player().getWorld().getGameTime());
    }
    public void setExpCooldown(int ticks) { change("expcooldown", Math.max(0, ticks)); }

    public boolean getAffectsSpawning() { return !askEntity("affectsspawning").equals("0"); }
    public void setAffectsSpawning(boolean affects) { askEntity("affectsspawning " + (affects ? 1 : 0)); }
    public boolean hasSeenWinScreen() { return askEntity("credits").equals("1"); }
    public void setHasSeenWinScreen(boolean seen) { askEntity("credits " + (seen ? 1 : 0)); }
    public void saveData() { control("savedata"); }

    public void openVirtualSign(io.papermc.paper.math.Position block, org.bukkit.block.sign.Side side) {
        if (block == null || side == null) {
            throw new IllegalArgumentException("block and side cannot be null");
        }
        Bridge.world("player " + player().getUniqueId() + " virtualsign " + block.blockX() + " " + block.blockY()
                + " " + block.blockZ() + " " + (side == org.bukkit.block.sign.Side.FRONT ? 1 : 0));
    }

    public java.util.concurrent.CompletableFuture<byte[]> retrieveCookie(org.bukkit.NamespacedKey key) {
        if (key == null) {
            throw new IllegalArgumentException("Cookie key cannot be null");
        }
        var future = PluginState.awaitCookie(player().getUniqueId(), key.toString());
        control("cookiereq " + key);
        return future;
    }
    /** {@code Player.canCriticalAttack}. */
    public boolean canCriticalAttack(Entity target) {
        var p = player();
        return p.getFallDistance() > 0 && !p.isOnGround() && !p.isClimbing() && !p.isInWater()
                && !p.hasPotionEffect(org.bukkit.potion.PotionEffectType.BLINDNESS) && !p.isInsideVehicle()
                && target instanceof LivingEntity && !p.isSprinting();
    }
    public org.bukkit.entity.Firework fireworkBoost(ItemStack rocket) {
        var p = player();
        if (!p.isGliding()) throw new IllegalStateException("Player must be gliding");
        if (rocket == null || rocket.getType() != Material.FIREWORK_ROCKET) {
            throw new IllegalArgumentException("ItemStack must be a firework rocket");
        }
        return p.getWorld().spawn(p.getLocation(), org.bukkit.entity.Firework.class, f -> {
            f.setItem(rocket);
            f.setAttachedTo(p);
        });
    }

    // --- Audience ---

    public Pointers pointers() {
        var self = player();
        return Pointers.builder()
                .withDynamic(Identity.UUID, this::uuid)
                .withDynamic(Identity.NAME, self::getName)
                .withDynamic(Identity.DISPLAY_NAME, self::displayName)
                .withDynamic(Identity.LOCALE, self::locale)
                .withStatic(PermissionChecker.POINTER, self::permissionValue)
                .build();
    }

    public void showBossBar(BossBar bar) {
        if (player().isOnline()) {
            BossBars.show(uuid(), bar);
        }
    }

    public void hideBossBar(BossBar bar) { BossBars.hide(uuid(), bar); }

    public Iterable<? extends BossBar> activeBossBars() { return BossBars.of(uuid()); }

    public void openBook(Book book) {
        ItemStack item = new ItemStack(Material.WRITTEN_BOOK);
        BookMeta meta = (BookMeta) item.getItemMeta();
        // Пустые название и автор: предмет живёт у клиента один миг.
        meta.setTitle("");
        meta.setAuthor("");
        meta.addPages(book.pages().toArray(new Component[0]));
        item.setItemMeta(meta);
        sendBook(item);
    }

    public void openBook(ItemStack book) {
        if (book == null) {
            throw new IllegalArgumentException("ItemStack cannot be null");
        }
        if (book.getType() != Material.WRITTEN_BOOK) {
            throw new IllegalArgumentException("ItemStack must have a 'written_book_content' component");
        }
        sendBook(book);
    }

    private void sendBook(ItemStack book) { askEntity("openbook " + StackImpl.line(book)); }

    /** {@code ServerCommonPacketListenerImpl.packCallbacks}. */
    final PackCallbacks packCallbacks = new PackCallbacks();

    public void sendResourcePacks(ResourcePackRequest request) {
        if (request.replace()) {
            player().clearResourcePacks();
        }
        packCallbacks.expect(request);
        for (ResourcePackInfo pack : request.packs()) {
            String prompt = request.prompt() == null ? null : net.kyori.adventure.text.serializer.legacy
                    .LegacyComponentSerializer.legacySection().serialize(request.prompt());
            player().addResourcePack(pack.id(), pack.uri().toString(),
                    java.util.HexFormat.of().parseHex(pack.hash()), prompt, request.required());
        }
    }

    public void removeResourcePacks(UUID id, UUID... others) {
        player().removeResourcePack(id);
        for (UUID other : others) {
            player().removeResourcePack(other);
        }
    }

    public void sendMessage(UUID sender, String message) { player().sendMessage(message); }

    public void sendMessage(UUID sender, String... messages) { player().sendMessage(messages); }

    // --- разговоры ---

    public boolean beginConversation(Conversation conversation) { return conversations.begin(conversation); }

    public boolean isConversing() { return conversations.active(); }

    public void acceptConversationInput(String input) { conversations.accept(input); }

    public void abandonConversation(Conversation conversation) {
        abandonConversation(conversation,
                new ConversationAbandonedEvent(conversation, new ManuallyAbandonedConversationCanceller()));
    }

    public void abandonConversation(Conversation conversation, ConversationAbandonedEvent details) {
        conversations.abandon(conversation, details);
    }

    public void sendRawMessage(UUID sender, String message) { sendRawMessage(message); }

    // --- телепорт ---

    public boolean teleport(Entity target, TeleportCause cause) { return player().teleport(target.getLocation(), cause); }

    public boolean teleport(Location to, TeleportCause cause, io.papermc.paper.entity.TeleportFlag... flags) {
        List<io.papermc.paper.entity.TeleportFlag> set = List.of(flags);
        var self = player();
        boolean elsewhere = to.getWorld() != null && !to.getWorld().equals(self.getWorld());
        List<Entity> riders = self.getPassengers();
        if (!riders.isEmpty()) {
            // `RETAIN_PASSENGERS`: перенос в другой мир с пассажирами невозможен.
            if (set.contains(io.papermc.paper.entity.TeleportFlag.EntityState.RETAIN_PASSENGERS)) {
                if (elsewhere) {
                    return false;
                }
            } else {
                self.eject();
            }
        }
        if (self.isInsideVehicle()) {
            if (set.contains(io.papermc.paper.entity.TeleportFlag.EntityState.RETAIN_VEHICLE)) {
                if (elsewhere) {
                    return false;
                }
            } else {
                self.leaveVehicle();
            }
        }
        if (!set.contains(io.papermc.paper.entity.TeleportFlag.EntityState.RETAIN_OPEN_INVENTORY)) {
            self.closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason.TELEPORT);
        }
        return self.teleport(to, cause);
    }

    public CompletableFuture<Boolean> teleportAsync(Location to, TeleportCause cause,
            io.papermc.paper.entity.TeleportFlag... flags) {
        return CompletableFuture.completedFuture(teleport(to, cause, flags));
    }

    public void setRotation(io.papermc.paper.math.Angle yaw, io.papermc.paper.math.Angle pitch) {
        Location at = player().getLocation();
        player().setRotation(yaw.relative() ? at.getYaw() + yaw.degrees() : yaw.degrees(),
                pitch.relative() ? at.getPitch() + pitch.degrees() : pitch.degrees());
    }

    // --- выброс предметов ---

    public boolean dropItem(boolean all) {
        ItemStack held = player().getInventory().getItemInMainHand();
        return !held.isEmpty() && dropItem(player().getInventory().getHeldItemSlot(),
                all ? held.getAmount() : 1, false, null) != null;
    }

    public Item dropItem(int slot, int amount, boolean randomly, Consumer<Item> init) {
        PlayerInventory inv = player().getInventory();
        if (slot < 0 || slot >= inv.getSize()) {
            throw new IllegalArgumentException("Slot " + slot + " is not a valid inventory slot.");
        }
        return dropFrom(inv.getItem(slot), amount, randomly, init, rest -> inv.setItem(slot, rest));
    }

    public Item dropItem(EquipmentSlot slot, int amount, boolean randomly, Consumer<Item> init) {
        PlayerInventory inv = player().getInventory();
        return dropFrom(inv.getItem(slot), amount, randomly, init, rest -> inv.setItem(slot, rest));
    }

    private Item dropFrom(ItemStack from, int amount, boolean randomly, Consumer<Item> init, Consumer<ItemStack> put) {
        if (from == null || from.isEmpty() || amount <= 0) {
            return null;
        }
        ItemStack out = from.asQuantity(Math.min(amount, from.getAmount()));
        put.accept(from.getAmount() > out.getAmount() ? from.asQuantity(from.getAmount() - out.getAmount()) : null);
        return toss(out, randomly, true, init);
    }

    public Item dropItem(ItemStack stack, boolean randomly, Consumer<Item> init) {
        if (stack == null) {
            throw new IllegalArgumentException("Cannot drop a null itemstack");
        }
        return stack.isEmpty() ? null : toss(stack.clone(), randomly, false, init);
    }

    /** {@code LivingEntity.createItemStackToDrop} и событие игрока; отмена возвращает предмет. */
    private Item toss(ItemStack stack, boolean randomly, boolean event, Consumer<Item> init) {
        var self = player();
        var random = ThreadLocalRandom.current();
        Location hand = self.getEyeLocation().subtract(0, 0.3F, 0);
        Item item = self.getWorld().dropItem(hand, stack);
        item.setPickupDelay(40);
        item.setThrower(self.getUniqueId());
        if (randomly) {
            double speed = random.nextFloat() * 0.5F;
            double turn = random.nextFloat() * Math.PI * 2;
            item.setVelocity(new Vector(-Math.sin(turn) * speed, 0.2, Math.cos(turn) * speed));
        } else {
            double pitch = Math.toRadians(hand.getPitch());
            double yaw = Math.toRadians(hand.getYaw());
            double turn = random.nextFloat() * Math.PI * 2;
            double spread = 0.02 * random.nextFloat();
            item.setVelocity(new Vector(
                    -Math.sin(yaw) * Math.cos(pitch) * 0.3 + Math.cos(turn) * spread,
                    -Math.sin(pitch) * 0.3 + 0.1 + (random.nextFloat() - random.nextFloat()) * 0.1,
                    Math.cos(yaw) * Math.cos(pitch) * 0.3 + Math.sin(turn) * spread));
        }
        self.swingMainHand();
        if (init != null) {
            init.accept(item);
        }
        if (event) {
            var e = new PlayerDropItemEvent(self, item);
            Bukkit.getPluginManager().callEvent(e);
            if (e.isCancelled()) {
                ItemStack back = item.getItemStack();
                item.remove();
                PlayerInventory inv = self.getInventory();
                if (inv.getItemInMainHand().isEmpty()) {
                    inv.setItemInMainHand(back);
                } else {
                    inv.addItem(back);
                }
                return null;
            }
        }
        self.incrementStatistic(org.bukkit.Statistic.DROP, stack.getType(), stack.getAmount());
        self.incrementStatistic(org.bukkit.Statistic.DROP_COUNT);
        return item;
    }

    // --- настройки клиента ---

    private int[] client() {
        String[] f = askEntity("client").split(" ");
        return f.length < 4 ? new int[] {1, 0, 2, 0}
                : java.util.Arrays.stream(f).mapToInt(Integer::parseInt).toArray();
    }

    public MainHand getMainHand() { return client()[0] == 0 ? MainHand.LEFT : MainHand.RIGHT; }

    @SuppressWarnings("unchecked")
    public <T> T getClientOption(ClientOption<T> option) {
        Object value;
        if (option == ClientOption.MAIN_HAND) {
            value = getMainHand();
        } else if (option == ClientOption.SKIN_PARTS) {
            value = Stub.of(com.destroystokyo.paper.SkinParts.class, new PlayerEventTable.Skin(client()[1]));
        } else if (option == ClientOption.VIEW_DISTANCE) {
            value = player().getClientViewDistance();
        } else if (option == ClientOption.TEXT_FILTERING_ENABLED) {
            value = client()[3] != 0;
        } else if (option == ClientOption.LOCALE) {
            value = player().getLocale();
        } else if (option == ClientOption.ALLOW_SERVER_LISTINGS) {
            value = player().isAllowingServerListings();
        } else if (option == ClientOption.CHAT_COLORS_ENABLED) {
            value = true;
        } else if (option == ClientOption.CHAT_VISIBILITY) {
            value = ClientOption.ChatVisibility.FULL;
        } else if (option == ClientOption.PARTICLE_VISIBILITY) {
            value = ClientOption.ParticleVisibility.ALL;
        } else {
            throw new IllegalArgumentException("Unknown settings type");
        }
        return (T) value;
    }

    public boolean isAllowingServerListings() { return true; }

    // --- движение ---

    public float getBodyYaw() { return player().getLocation().getYaw(); }

    public boolean isJumping() { return player().getCurrentInput().isJump(); }

    public float getSidewaysMovement() {
        Input in = player().getCurrentInput();
        return (in.isLeft() ? 1 : 0) - (in.isRight() ? 1 : 0);
    }

    public float getForwardsMovement() {
        Input in = player().getCurrentInput();
        return (in.isForward() ? 1 : 0) - (in.isBackward() ? 1 : 0);
    }

    public float getUpwardsMovement() { return 0; }

    public void wakeup(boolean setSpawn) {
        if (!player().isSleeping()) {
            throw new IllegalStateException("Cannot wakeup if not sleeping");
        }
        askEntity("wake");
    }

    // --- общее с прочими сущностями ---

    public void playEffect(org.bukkit.EntityEffect effect) {
        if (effect == null) {
            throw new IllegalArgumentException("Type cannot be null");
        }
        askEntity("status " + (effect.getData() & 0xff));
    }

    public void remove() {
        throw new UnsupportedOperationException("Cannot remove player " + player().getName()
                + ", use Player#kickPlayer(String) instead.");
    }

    public Component customName() { return shared().customName(); }
    public void customName(Component name) { shared().customName(name); }
    public String getCustomName() { return shared().getCustomName(); }
    public void setCustomName(String name) { shared().setCustomName(name); }
    public boolean isCustomNameVisible() { return shared().isCustomNameVisible(); }
    public void setCustomNameVisible(boolean visible) { shared().setCustomNameVisible(visible); }
    public boolean isSilent() { return shared().isSilent(); }
    public void setSilent(boolean silent) { shared().setSilent(silent); }
    public boolean hasGravity() { return shared().hasGravity(); }
    public void setGravity(boolean gravity) { shared().setGravity(gravity); }

    public Component teamDisplayName() {
        var team = Bukkit.getScoreboardManager().getMainScoreboard().getEntryTeam(player().getName());
        Component name = player().displayName();
        return team == null ? name : Component.empty().append(team.prefix()).append(name).append(team.suffix());
    }

    public java.util.Set<org.bukkit.entity.Player> getTrackedPlayers() { return player().getTrackedBy(); }

    public net.kyori.adventure.sound.Sound.Source soundSource() { return net.kyori.adventure.sound.Sound.Source.PLAYER; }

    public TriState getFrictionState() { return TriState.NOT_SET; }

    public TriState hasFlyingFallDamage() { return TriState.NOT_SET; }

    public float getSoundVolume() { return 1; }

    public float getSoundPitch() {
        var random = ThreadLocalRandom.current();
        return (random.nextFloat() - random.nextFloat()) * 0.2F + 1;
    }

    public void setAI(boolean ai) { /* `CraftPlayer`: у игрока ИИ нет. */ }

    public void setRemoveWhenFarAway(boolean remove) { }

    public Entity getLeashHolder() { throw new IllegalStateException("Entity not leashed"); }

    public boolean setLeashHolder(Entity holder) { return false; }

    public Map<String, Object> serialize() { return Map.of("name", player().getName()); }

    public void setSendViewDistance(int distance) { setViewDistance(distance); }

    // --- баны без выгона по умолчанию ---

    public org.bukkit.BanEntry<?> ban(String reason, java.util.Date until, String source) {
        return ban(reason, until, source, true);
    }

    public org.bukkit.BanEntry<?> ban(String reason, java.time.Instant until, String source) {
        return ban(reason, until, source, true);
    }

    public org.bukkit.BanEntry<?> ban(String reason, java.time.Duration time, String source) {
        return ban(reason, time, source, true);
    }
}
