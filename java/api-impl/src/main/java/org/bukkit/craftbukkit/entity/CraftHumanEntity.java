package org.bukkit.craftbukkit.entity;

import dev.chunkwake.bridge.PlayerCalls;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.permissions.PermissionAttachmentInfo;

/**
 * Настоящий класс игрока (а не динамический прокси), как {@code CraftPlayer}
 * в CraftBukkit. Нужен плагинам, которые работают с игроком через поле
 * {@code perm} (LuckPerms: {@code PermissibleInjector}).
 *
 * <p>Все методы {@code Player} делегируются в {@code PlayerImpl} через
 * {@link PlayerCalls}; права обслуживает {@link #perm}, который плагин прав
 * может заменить своим {@code Permissible}.
 */
public class CraftHumanEntity extends CraftLivingEntity implements org.bukkit.entity.Player {
    /** Поле, которое ищет LuckPerms (`CraftHumanEntity.perm`). */
    public PermissibleBase perm;
    /** CraftBukkit-поля: их читают NMS-плагины через FakeCraftPlayer. */
    public final org.bukkit.craftbukkit.CraftServer server;
    public final net.minecraft.server.level.ServerPlayer entity;

    /** Прямые вызовы в {@code handle}: обёртка собрана под его класс. */
    private org.bukkit.entity.Player api;
    /** Для какого {@code handle} собрана {@link #api} (его меняет {@code setHandle}). */
    private Object bound;

    private org.bukkit.entity.Player api() {
        if (this.bound != this.handle) {
            Object handle = this.handle;
            this.api = PlayerCalls.bind(handle, this);
            this.bound = handle;
        }
        return this.api;
    }

    /** `false`, пока `PermissibleBase` ещё в своём конструкторе. */
    private boolean ready;

    public CraftHumanEntity(Object handle) {
        this(handle, null, null);
    }

    /** Конструктор как у CraftBukkit: `CraftHumanEntity(CraftServer, Entity)`. */
    public CraftHumanEntity(org.bukkit.craftbukkit.CraftServer server,
            net.minecraft.server.level.ServerPlayer entity) {
        this(entity, server, entity);
    }

    private CraftHumanEntity(Object handle, org.bukkit.craftbukkit.CraftServer server,
            net.minecraft.server.level.ServerPlayer entity) {
        super(handle);
        this.server = server;
        this.entity = entity;
        this.perm = new PermissibleBase(this);
        this.ready = true;
    }

    @Override public boolean hasPermission(String name) { return this.perm.hasPermission(name); }
    @Override public boolean hasPermission(Permission perm) { return this.perm.hasPermission(perm); }
    @Override public boolean isPermissionSet(String name) { return this.perm.isPermissionSet(name); }
    @Override public boolean isPermissionSet(Permission perm) { return this.perm.isPermissionSet(perm); }
    @Override public PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin) { return this.perm.addAttachment(plugin); }
    @Override public PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value) { return this.perm.addAttachment(plugin, name, value); }
    @Override public PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, int ticks) { return this.perm.addAttachment(plugin, ticks); }
    @Override public PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value, int ticks) { return this.perm.addAttachment(plugin, name, value, ticks); }
    @Override public void removeAttachment(PermissionAttachment attachment) { this.perm.removeAttachment(attachment); }
    @Override public void recalculatePermissions() { this.perm.recalculatePermissions(); }
    @Override public java.util.Set<PermissionAttachmentInfo> getEffectivePermissions() { return this.perm.getEffectivePermissions(); }
    // В CraftBukkit `isOp`/`setOp` идут в handle (сервер), а не в Permissible:
    // иначе `PermissibleBase.<init>` -> `recalculatePermissions` -> `isOp`
    // зациклится на ещё не созданном поле.
    @Override public boolean isOp() {
        if (!this.ready) {
            return false;
        }
        return this.api().isOp();
    }
    @Override public void setOp(boolean value) {
        this.api().setOp(value);
    }

    @Override public java.lang.String getName() {
        return this.api().getName();
    }

    @Override public java.util.Locale locale() {
        return this.api().locale();
    }

    @Override public net.kyori.adventure.identity.Identity identity() {
        return this.api().identity();
    }

    @Override public java.net.InetSocketAddress getAddress() {
        return this.api().getAddress();
    }

    @Override public void transfer(java.lang.String p0, int p1) {
        this.api().transfer(p0, p1);
    }

    @Override public void displayName(net.kyori.adventure.text.Component p0) {
        this.api().displayName(p0);
    }

    @Override public net.kyori.adventure.text.Component displayName() {
        return this.api().displayName();
    }

    @Override public java.lang.String getDisplayName() {
        return this.api().getDisplayName();
    }

    @Override public java.lang.String getLocale() {
        return this.api().getLocale();
    }

    @Override public void setLevel(int p0) {
        this.api().setLevel(p0);
    }

    @Override public int getLevel() {
        return this.api().getLevel();
    }

    @Override public void hideEntity(org.bukkit.plugin.Plugin p0, org.bukkit.entity.Entity p1) {
        this.api().hideEntity(p0, p1);
    }

    @Override public void kick() {
        this.api().kick();
    }

    @Override public void kick(net.kyori.adventure.text.Component p0, org.bukkit.event.player.PlayerKickEvent.Cause p1) {
        this.api().kick(p0, p1);
    }

    @Override public void kick(net.kyori.adventure.text.Component p0) {
        this.api().kick(p0);
    }

    @Override public org.bukkit.BanEntry banIp(java.lang.String p0, java.time.Duration p1, java.lang.String p2, boolean p3) {
        return this.api().banIp(p0, p1, p2, p3);
    }

    @Override public org.bukkit.BanEntry banIp(java.lang.String p0, java.time.Instant p1, java.lang.String p2, boolean p3) {
        return this.api().banIp(p0, p1, p2, p3);
    }

    @Override public org.bukkit.BanEntry banIp(java.lang.String p0, java.util.Date p1, java.lang.String p2, boolean p3) {
        return this.api().banIp(p0, p1, p2, p3);
    }

    @Override public boolean isOnGround() {
        return this.api().isOnGround();
    }

    @Override public void playNote(org.bukkit.Location p0, org.bukkit.Instrument p1, org.bukkit.Note p2) {
        this.api().playNote(p0, p1, p2);
    }

    @Override public void playNote(org.bukkit.Location p0, byte p1, byte p2) {
        this.api().playNote(p0, p1, p2);
    }

    @Override public void saveData() {
        this.api().saveData();
    }

    @Override public void stopSound(java.lang.String p0) {
        this.api().stopSound(p0);
    }

    @Override public void stopSound(org.bukkit.SoundCategory p0) {
        this.api().stopSound(p0);
    }

    @Override public void stopSound(org.bukkit.Sound p0) {
        this.api().stopSound(p0);
    }

    @Override public void stopSound(org.bukkit.Sound p0, org.bukkit.SoundCategory p1) {
        this.api().stopSound(p0, p1);
    }

    @Override public void stopSound(java.lang.String p0, org.bukkit.SoundCategory p1) {
        this.api().stopSound(p0, p1);
    }

    @Override public io.papermc.paper.entity.PlayerGiveResult give(org.bukkit.inventory.ItemStack[] p0) {
        return this.api().give(p0);
    }

    @Override public io.papermc.paper.entity.PlayerGiveResult give(java.util.Collection p0, boolean p1) {
        return this.api().give(p0, p1);
    }

    @Override public io.papermc.paper.entity.PlayerGiveResult give(java.util.Collection p0) {
        return this.api().give(p0);
    }

    @Override public boolean isSneaking() {
        return this.api().isSneaking();
    }

    @Override public void loadData() {
        this.api().loadData();
    }

    @Override public void playSound(org.bukkit.Location p0, org.bukkit.Sound p1, org.bukkit.SoundCategory p2, float p3, float p4) {
        this.api().playSound(p0, p1, p2, p3, p4);
    }

    @Override public void playSound(org.bukkit.Location p0, java.lang.String p1, float p2, float p3) {
        this.api().playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(org.bukkit.Location p0, org.bukkit.Sound p1, float p2, float p3) {
        this.api().playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, org.bukkit.Sound p1, org.bukkit.SoundCategory p2, float p3, float p4, long p5) {
        this.api().playSound(p0, p1, p2, p3, p4, p5);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, org.bukkit.Sound p1, float p2, float p3) {
        this.api().playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, java.lang.String p1, float p2, float p3) {
        this.api().playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, org.bukkit.Sound p1, org.bukkit.SoundCategory p2, float p3, float p4) {
        this.api().playSound(p0, p1, p2, p3, p4);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, java.lang.String p1, org.bukkit.SoundCategory p2, float p3, float p4) {
        this.api().playSound(p0, p1, p2, p3, p4);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0, io.papermc.paper.math.Position p1) {
        this.api().playSound(p0, p1);
    }

    @Override public void playSound(org.bukkit.entity.Entity p0, java.lang.String p1, org.bukkit.SoundCategory p2, float p3, float p4, long p5) {
        this.api().playSound(p0, p1, p2, p3, p4, p5);
    }

    @Override public void playSound(org.bukkit.Location p0, java.lang.String p1, org.bukkit.SoundCategory p2, float p3, float p4) {
        this.api().playSound(p0, p1, p2, p3, p4);
    }

    @Override public void playSound(org.bukkit.Location p0, org.bukkit.Sound p1, org.bukkit.SoundCategory p2, float p3, float p4, long p5) {
        this.api().playSound(p0, p1, p2, p3, p4, p5);
    }

    @Override public void playSound(org.bukkit.Location p0, java.lang.String p1, org.bukkit.SoundCategory p2, float p3, float p4, long p5) {
        this.api().playSound(p0, p1, p2, p3, p4, p5);
    }

    @Override public org.bukkit.entity.Player.Spigot spigot() {
        return this.api().spigot();
    }

    @Override public void playEffect(org.bukkit.Location p0, org.bukkit.Effect p1, int p2) {
        this.api().playEffect(p0, p1, p2);
    }

    @Override public void playEffect(org.bukkit.Location p0, org.bukkit.Effect p1, java.lang.Object p2) {
        this.api().playEffect(p0, p1, p2);
    }

    @Override public void giveExp(int p0, boolean p1) {
        this.api().giveExp(p0, p1);
    }

    @Override public void giveExp(int p0) {
        this.api().giveExp(p0);
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.util.Date p1, java.lang.String p2, boolean p3) {
        return this.api().ban(p0, p1, p2, p3);
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.time.Instant p1, java.lang.String p2, boolean p3) {
        return this.api().ban(p0, p1, p2, p3);
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.time.Duration p1, java.lang.String p2, boolean p3) {
        return this.api().ban(p0, p1, p2, p3);
    }

    @Override public void openSign(org.bukkit.block.Sign p0, org.bukkit.block.sign.Side p1) {
        this.api().openSign(p0, p1);
    }

    @Override public void openSign(org.bukkit.block.Sign p0) {
        this.api().openSign(p0);
    }

    @Override public void chat(java.lang.String p0) {
        this.api().chat(p0);
    }

    @Override public boolean breakBlock(org.bukkit.block.Block p0) {
        return this.api().breakBlock(p0);
    }

    @Override public void showEntity(org.bukkit.plugin.Plugin p0, org.bukkit.entity.Entity p1) {
        this.api().showEntity(p0, p1);
    }

    @Override public void sendMap(org.bukkit.map.MapView p0) {
        this.api().sendMap(p0);
    }

    @Override public void kickPlayer(java.lang.String p0) {
        this.api().kickPlayer(p0);
    }

    @Override public void lookAt(org.bukkit.entity.Entity p0, io.papermc.paper.entity.LookAnchor p1, io.papermc.paper.entity.LookAnchor p2) {
        this.api().lookAt(p0, p1, p2);
    }

    @Override public void hidePlayer(org.bukkit.entity.Player p0) {
        this.api().hidePlayer(p0);
    }

    @Override public void hidePlayer(org.bukkit.plugin.Plugin p0, org.bukkit.entity.Player p1) {
        this.api().hidePlayer(p0, p1);
    }

    @Override public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] p0) {
        this.api().showTitle(p0);
    }

    @Override public void showTitle(net.md_5.bungee.api.chat.BaseComponent p0) {
        this.api().showTitle(p0);
    }

    @Override public void showTitle(net.md_5.bungee.api.chat.BaseComponent p0, net.md_5.bungee.api.chat.BaseComponent p1, int p2, int p3, int p4) {
        this.api().showTitle(p0, p1, p2, p3, p4);
    }

    @Override public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] p0, net.md_5.bungee.api.chat.BaseComponent[] p1, int p2, int p3, int p4) {
        this.api().showTitle(p0, p1, p2, p3, p4);
    }

    @Override public void showPlayer(org.bukkit.plugin.Plugin p0, org.bukkit.entity.Player p1) {
        this.api().showPlayer(p0, p1);
    }

    @Override public void showPlayer(org.bukkit.entity.Player p0) {
        this.api().showPlayer(p0);
    }

    @Override public void hideTitle() {
        this.api().hideTitle();
    }

    @Override public void sendTitle(java.lang.String p0, java.lang.String p1, int p2, int p3, int p4) {
        this.api().sendTitle(p0, p1, p2, p3, p4);
    }

    @Override public void sendTitle(java.lang.String p0, java.lang.String p1) {
        this.api().sendTitle(p0, p1);
    }

    @Override public void sendTitle(com.destroystokyo.paper.Title p0) {
        this.api().sendTitle(p0);
    }

    @Override public int getPing() {
        return this.api().getPing();
    }

    @Override public void setExp(float p0) {
        this.api().setExp(p0);
    }

    @Override public boolean listPlayer(org.bukkit.entity.Player p0) {
        return this.api().listPlayer(p0);
    }

    @Override public void setFlying(boolean p0) {
        this.api().setFlying(p0);
    }

    @Override public void resetTitle() {
        this.api().resetTitle();
    }

    @Override public void openBook(org.bukkit.inventory.ItemStack p0) {
        this.api().openBook(p0);
    }

    @Override public void sendLinks(org.bukkit.ServerLinks p0) {
        this.api().sendLinks(p0);
    }

    @Override public float getExp() {
        return this.api().getExp();
    }

    @Override public boolean isListed(org.bukkit.entity.Player p0) {
        return this.api().isListed(p0);
    }

    @Override public boolean isFlying() {
        return this.api().isFlying();
    }

    @Override public boolean canSee(org.bukkit.entity.Entity p0) {
        return this.api().canSee(p0);
    }

    @Override public boolean canSee(org.bukkit.entity.Player p0) {
        return this.api().canSee(p0);
    }

    @Override public void sendBlockUpdate(org.bukkit.Location p0, org.bukkit.block.TileState p1) {
        this.api().sendBlockUpdate(p0, p1);
    }

    @Override public long getPlayerTimeOffset() {
        return this.api().getPlayerTimeOffset();
    }

    @Override public float getWalkSpeed() {
        return this.api().getWalkSpeed();
    }

    @Override public void setTexturePack(java.lang.String p0) {
        this.api().setTexturePack(p0);
    }

    @Override public void updateInventory() {
        this.api().updateInventory();
    }

    @Override public void showWinScreen() {
        this.api().showWinScreen();
    }

    @Override public long getPlayerTime() {
        return this.api().getPlayerTime();
    }

    @Override public void sendHurtAnimation(float p0) {
        this.api().sendHurtAnimation(p0);
    }

    @Override public boolean isPlayerTimeRelative() {
        return this.api().isPlayerTimeRelative();
    }

    @Override public void resetPlayerWeather() {
        this.api().resetPlayerWeather();
    }

    @Override public org.bukkit.GameMode getPreviousGameMode() {
        return this.api().getPreviousGameMode();
    }

    @Override public int getExpCooldown() {
        return this.api().getExpCooldown();
    }

    @Override public float getFlySpeed() {
        return this.api().getFlySpeed();
    }

    @Override public boolean hasResourcePack() {
        return this.api().hasResourcePack();
    }

    @Override public void addResourcePack(java.util.UUID p0, java.lang.String p1, byte[] p2, java.lang.String p3, boolean p4) {
        this.api().addResourcePack(p0, p1, p2, p3, p4);
    }

    @Override public void removeResourcePack(java.util.UUID p0) {
        this.api().removeResourcePack(p0);
    }

    @Override public void setAllowFlight(boolean p0) {
        this.api().setAllowFlight(p0);
    }

    @Override public void resetFlyingTicks() {
        this.api().resetFlyingTicks();
    }

    @Override public void setFlyingFallDamage(net.kyori.adventure.util.TriState p0) {
        this.api().setFlyingFallDamage(p0);
    }

    @Override public void removeResourcePacks() {
        this.api().removeResourcePacks();
    }

    @Override public void resetPlayerTime() {
        this.api().resetPlayerTime();
    }

    @Override public java.lang.String getResourcePackHash() {
        return this.api().getResourcePackHash();
    }

    @Override public void setFlySpeed(float p0) {
        this.api().setFlySpeed(p0);
    }

    @Override public void setSubtitle(net.md_5.bungee.api.chat.BaseComponent[] p0) {
        this.api().setSubtitle(p0);
    }

    @Override public void setSubtitle(net.md_5.bungee.api.chat.BaseComponent p0) {
        this.api().setSubtitle(p0);
    }

    @Override public void addCustomChatCompletions(java.util.Collection p0) {
        this.api().addCustomChatCompletions(p0);
    }

    @Override public void sendEquipmentChange(org.bukkit.entity.LivingEntity p0, java.util.Map p1) {
        this.api().sendEquipmentChange(p0, p1);
    }

    @Override public void sendEquipmentChange(org.bukkit.entity.LivingEntity p0, org.bukkit.inventory.EquipmentSlot p1, org.bukkit.inventory.ItemStack p2) {
        this.api().sendEquipmentChange(p0, p1, p2);
    }

    @Override public boolean unlistPlayer(org.bukkit.entity.Player p0) {
        return this.api().unlistPlayer(p0);
    }

    @Override public void setWalkSpeed(float p0) {
        this.api().setWalkSpeed(p0);
    }

    @Override public void setPlayerWeather(org.bukkit.WeatherType p0) {
        this.api().setPlayerWeather(p0);
    }

    @Override public void sendPotionEffectChange(org.bukkit.entity.LivingEntity p0, org.bukkit.potion.PotionEffect p1) {
        this.api().sendPotionEffectChange(p0, p1);
    }

    @Override public void setCustomChatCompletions(java.util.Collection p0) {
        this.api().setCustomChatCompletions(p0);
    }

    @Override public boolean getAllowFlight() {
        return this.api().getAllowFlight();
    }

    @Override public void sendExperienceChange(float p0) {
        this.api().sendExperienceChange(p0);
    }

    @Override public void sendExperienceChange(float p0, int p1) {
        this.api().sendExperienceChange(p0, p1);
    }

    @Override public void setHasSeenWinScreen(boolean p0) {
        this.api().setHasSeenWinScreen(p0);
    }

    @Override public void setTitleTimes(int p0, int p1, int p2) {
        this.api().setTitleTimes(p0, p1, p2);
    }

    @Override public int getTotalExperience() {
        return this.api().getTotalExperience();
    }

    @Override public boolean hasSeenWinScreen() {
        return this.api().hasSeenWinScreen();
    }

    @Override public void sendBlockChange(org.bukkit.Location p0, org.bukkit.Material p1, byte p2) {
        this.api().sendBlockChange(p0, p1, p2);
    }

    @Override public void sendBlockChange(org.bukkit.Location p0, org.bukkit.block.data.BlockData p1) {
        this.api().sendBlockChange(p0, p1);
    }

    @Override public void giveExpLevels(int p0) {
        this.api().giveExpLevels(p0);
    }

    @Override public void updateTitle(com.destroystokyo.paper.Title p0) {
        this.api().updateTitle(p0);
    }

    @Override public void sendActionBar(java.lang.String p0) {
        this.api().sendActionBar(p0);
    }

    @Override public void sendActionBar(char p0, java.lang.String p1) {
        this.api().sendActionBar(p0, p1);
    }

    @Override public void sendActionBar(net.md_5.bungee.api.chat.BaseComponent[] p0) {
        this.api().sendActionBar(p0);
    }

    @Override public void setExpCooldown(int p0) {
        this.api().setExpCooldown(p0);
    }

    @Override public int applyMending(int p0) {
        return this.api().applyMending(p0);
    }

    @Override public net.kyori.adventure.util.TriState hasFlyingFallDamage() {
        return this.api().hasFlyingFallDamage();
    }

    @Override public void setTotalExperience(int p0) {
        this.api().setTotalExperience(p0);
    }

    @Override public org.bukkit.WeatherType getPlayerWeather() {
        return this.api().getPlayerWeather();
    }

    @Override public void setPlayerTime(long p0, boolean p1) {
        this.api().setPlayerTime(p0, p1);
    }

    @Override public void stopAllSounds() {
        this.api().stopAllSounds();
    }

    @Override public void resetCooldown() {
        this.api().resetCooldown();
    }

    @Override public void sendEntityEffect(org.bukkit.EntityEffect p0, org.bukkit.entity.Entity p1) {
        this.api().sendEntityEffect(p0, p1);
    }

    @Override public void setWardenWarningCooldown(int p0) {
        this.api().setWardenWarningCooldown(p0);
    }

    @Override public java.time.Duration getIdleDuration() {
        return this.api().getIdleDuration();
    }

    @Override public int getDeathScreenScore() {
        return this.api().getDeathScreenScore();
    }

    @Override public void setHealthScaled(boolean p0) {
        this.api().setHealthScaled(p0);
    }

    @Override public org.bukkit.WorldBorder getWorldBorder() {
        return this.api().getWorldBorder();
    }

    @Override public int getClientViewDistance() {
        return this.api().getClientViewDistance();
    }

    @Override public boolean getAffectsSpawning() {
        return this.api().getAffectsSpawning();
    }

    @Override public void setScoreboard(org.bukkit.scoreboard.Scoreboard p0) {
        this.api().setScoreboard(p0);
    }

    @Override public double getHealthScale() {
        return this.api().getHealthScale();
    }

    @Override public int getSimulationDistance() {
        return this.api().getSimulationDistance();
    }

    @Override public void updateCommands() {
        this.api().updateCommands();
    }

    @Override public boolean isAllowingServerListings() {
        return this.api().isAllowingServerListings();
    }

    @Override public org.bukkit.entity.Entity getSpectatorTarget() {
        return this.api().getSpectatorTarget();
    }

    @Override public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile p0) {
        this.api().setPlayerProfile(p0);
    }

    @Override public void setSendViewDistance(int p0) {
        this.api().setSendViewDistance(p0);
    }

    @Override public boolean isHealthScaled() {
        return this.api().isHealthScaled();
    }

    @Override public int getNoTickViewDistance() {
        return this.api().getNoTickViewDistance();
    }

    @Override public float getCooledAttackStrength(float p0) {
        return this.api().getCooledAttackStrength(p0);
    }

    @Override public void setRotation(float p0, float p1) {
        this.api().setRotation(p0, p1);
    }

    @Override public void setRotation(io.papermc.paper.math.Angle p0, io.papermc.paper.math.Angle p1) {
        this.api().setRotation(p0, p1);
    }

    @Override public void setSpectatorTarget(org.bukkit.entity.Entity p0) {
        this.api().setSpectatorTarget(p0);
    }

    @Override public void setSimulationDistance(int p0) {
        this.api().setSimulationDistance(p0);
    }

    @Override public void openVirtualSign(io.papermc.paper.math.Position p0, org.bukkit.block.sign.Side p1) {
        this.api().openVirtualSign(p0, p1);
    }

    @Override public int getWardenWarningLevel() {
        return this.api().getWardenWarningLevel();
    }

    @Override public java.util.Set getSentChunkKeys() {
        return this.api().getSentChunkKeys();
    }

    @Override public int getSendViewDistance() {
        return this.api().getSendViewDistance();
    }

    @Override public void setHealthScale(double p0) {
        this.api().setHealthScale(p0);
    }

    @Override public org.bukkit.advancement.AdvancementProgress getAdvancementProgress(org.bukkit.advancement.Advancement p0) {
        return this.api().getAdvancementProgress(p0);
    }

    @Override public void setNoTickViewDistance(int p0) {
        this.api().setNoTickViewDistance(p0);
    }

    @Override public float getCooldownPeriod() {
        return this.api().getCooldownPeriod();
    }

    @Override public void sendOpLevel(byte p0) {
        this.api().sendOpLevel(p0);
    }

    @Override public void setWardenWarningLevel(int p0) {
        this.api().setWardenWarningLevel(p0);
    }

    @Override public void sendHealthUpdate(double p0, int p1, float p2) {
        this.api().sendHealthUpdate(p0, p1, p2);
    }

    @Override public void sendHealthUpdate() {
        this.api().sendHealthUpdate();
    }

    @Override public io.papermc.paper.connection.PlayerGameConnection getConnection() {
        return this.api().getConnection();
    }

    @Override public io.papermc.paper.entity.PlayerPostEffects postEffects() {
        return this.api().postEffects();
    }

    @Override public void increaseWardenWarningLevel() {
        this.api().increaseWardenWarningLevel();
    }

    @Override public org.bukkit.entity.Firework boostElytra(org.bukkit.inventory.ItemStack p0) {
        return this.api().boostElytra(p0);
    }

    @Override public int getWardenWarningCooldown() {
        return this.api().getWardenWarningCooldown();
    }

    @Override public net.kyori.adventure.text.event.HoverEvent asHoverEvent(java.util.function.UnaryOperator p0) {
        return this.api().asHoverEvent(p0);
    }

    @Override public void resetIdleDuration() {
        this.api().resetIdleDuration();
    }

    @Override public java.util.Set getSentChunks() {
        return this.api().getSentChunks();
    }

    @Override public void setDeathScreenScore(int p0) {
        this.api().setDeathScreenScore(p0);
    }

    @Override public org.bukkit.scoreboard.Scoreboard getScoreboard() {
        return this.api().getScoreboard();
    }

    @Override public void setAffectsSpawning(boolean p0) {
        this.api().setAffectsSpawning(p0);
    }

    @Override public void showDemoScreen() {
        this.api().showDemoScreen();
    }

    @Override public void unsetFixedPose() {
        this.api().unsetFixedPose();
    }

    @Override public void setWorldBorder(org.bukkit.WorldBorder p0) {
        this.api().setWorldBorder(p0);
    }

    @Override public java.lang.String getClientBrandName() {
        return this.api().getClientBrandName();
    }

    @Override public void setBedSpawnLocation(org.bukkit.Location p0) {
        this.api().setBedSpawnLocation(p0);
    }

    @Override public void setBedSpawnLocation(org.bukkit.Location p0, boolean p1) {
        this.api().setBedSpawnLocation(p0, p1);
    }

    @Override public void setRespawnLocation(org.bukkit.Location p0) {
        this.api().setRespawnLocation(p0);
    }

    @Override public void setRespawnLocation(org.bukkit.Location p0, boolean p1) {
        this.api().setRespawnLocation(p0, p1);
    }

    @Override public org.bukkit.Location getRespawnLocation() {
        return this.api().getRespawnLocation();
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, java.lang.Object p3) {
        this.api().spawnParticle(p0, p1, p2, p3);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, double p3, double p4, double p5, double p6) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, double p3, double p4, double p5) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4) {
        this.api().spawnParticle(p0, p1, p2, p3, p4);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, double p3, double p4, double p5, java.lang.Object p6) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7, java.lang.Object p8) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, java.lang.Object p5) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, double p3, double p4, double p5, double p6, java.lang.Object p7, boolean p8) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7, double p8, java.lang.Object p9, boolean p10) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7, double p8, double p9, double p10, java.lang.Object p11, boolean p12, org.bukkit.Particle.RandomizationType p13) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11, p12, p13);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2) {
        this.api().spawnParticle(p0, p1, p2);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7, double p8, java.lang.Object p9) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8, p9);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, org.bukkit.Location p1, int p2, double p3, double p4, double p5, double p6, java.lang.Object p7) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7);
    }

    @Override public void spawnParticle(org.bukkit.Particle p0, double p1, double p2, double p3, int p4, double p5, double p6, double p7, double p8) {
        this.api().spawnParticle(p0, p1, p2, p3, p4, p5, p6, p7, p8);
    }

    @Override public int getViewDistance() {
        return this.api().getViewDistance();
    }

    @Override public net.kyori.adventure.text.Component playerListFooter() {
        return this.api().playerListFooter();
    }

    @Override public boolean isChunkSent(org.bukkit.Chunk p0) {
        return this.api().isChunkSent(p0);
    }

    @Override public boolean isChunkSent(long p0) {
        return this.api().isChunkSent(p0);
    }

    @Override public java.lang.String getPlayerListName() {
        return this.api().getPlayerListName();
    }

    @Override public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent p0, net.md_5.bungee.api.chat.BaseComponent p1) {
        this.api().setPlayerListHeaderFooter(p0, p1);
    }

    @Override public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent[] p0, net.md_5.bungee.api.chat.BaseComponent[] p1) {
        this.api().setPlayerListHeaderFooter(p0, p1);
    }

    @Override public void setPlayerListHeaderFooter(java.lang.String p0, java.lang.String p1) {
        this.api().setPlayerListHeaderFooter(p0, p1);
    }

    @Override public void setCompassTarget(org.bukkit.Location p0) {
        this.api().setCompassTarget(p0);
    }

    @Override public org.bukkit.event.player.PlayerResourcePackStatusEvent.Status getResourcePackStatus() {
        return this.api().getResourcePackStatus();
    }

    @Override public java.lang.Iterable activeBossBars() {
        return this.api().activeBossBars();
    }

    @Override public void sendMessage(net.md_5.bungee.api.ChatMessageType p0, net.md_5.bungee.api.chat.BaseComponent[] p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent[] p0) {
        this.api().sendMessage(p0);
    }

    @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent p0) {
        this.api().sendMessage(p0);
    }

    @Override public void setViewDistance(int p0) {
        this.api().setViewDistance(p0);
    }

    @Override public java.lang.Object getClientOption(com.destroystokyo.paper.ClientOption p0) {
        return this.api().getClientOption(p0);
    }

    @Override public int getPlayerListOrder() {
        return this.api().getPlayerListOrder();
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.lang.String p1) {
        return this.api().banPlayerIP(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.util.Date p1) {
        return this.api().banPlayerIP(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.util.Date p1, java.lang.String p2) {
        return this.api().banPlayerIP(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.util.Date p1, java.lang.String p2, boolean p3) {
        return this.api().banPlayerIP(p0, p1, p2, p3);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.util.Date p1, boolean p2) {
        return this.api().banPlayerIP(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0) {
        return this.api().banPlayerIP(p0);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, boolean p1) {
        return this.api().banPlayerIP(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayerIP(java.lang.String p0, java.lang.String p1, boolean p2) {
        return this.api().banPlayerIP(p0, p1, p2);
    }

    @Override public void setDisplayName(java.lang.String p0) {
        this.api().setDisplayName(p0);
    }

    @Override public void setPlayerListOrder(int p0) {
        this.api().setPlayerListOrder(p0);
    }

    @Override public void sendMultiBlockChange(java.util.Map p0, boolean p1) {
        this.api().sendMultiBlockChange(p0, p1);
    }

    @Override public void sendMultiBlockChange(java.util.Map p0) {
        this.api().sendMultiBlockChange(p0);
    }

    @Override public org.bukkit.BanEntry banPlayerFull(java.lang.String p0, java.lang.String p1) {
        return this.api().banPlayerFull(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayerFull(java.lang.String p0) {
        return this.api().banPlayerFull(p0);
    }

    @Override public org.bukkit.BanEntry banPlayerFull(java.lang.String p0, java.util.Date p1, java.lang.String p2) {
        return this.api().banPlayerFull(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry banPlayerFull(java.lang.String p0, java.util.Date p1) {
        return this.api().banPlayerFull(p0, p1);
    }

    @Override public void sendBlockChanges(java.util.Collection p0) {
        this.api().sendBlockChanges(p0);
    }

    @Override public void sendBlockChanges(java.util.Collection p0, boolean p1) {
        this.api().sendBlockChanges(p0, p1);
    }

    @Override public void showElderGuardian() {
        this.api().showElderGuardian();
    }

    @Override public void showElderGuardian(boolean p0) {
        this.api().showElderGuardian(p0);
    }

    @Override public net.kyori.adventure.text.object.ObjectContents asObjectContents() {
        return this.api().asObjectContents();
    }

    @Override public net.kyori.adventure.text.Component playerListName() {
        return this.api().playerListName();
    }

    @Override public void playerListName(net.kyori.adventure.text.Component p0) {
        this.api().playerListName(p0);
    }

    @Override public net.kyori.adventure.text.Component playerListHeader() {
        return this.api().playerListHeader();
    }

    @Override public void setPlayerListName(java.lang.String p0) {
        this.api().setPlayerListName(p0);
    }

    @Override public void setPlayerListHeader(java.lang.String p0) {
        this.api().setPlayerListHeader(p0);
    }

    @Override public java.lang.String getPlayerListHeader() {
        return this.api().getPlayerListHeader();
    }

    @Override public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() {
        return this.api().getPlayerProfile();
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.lang.String[] p1) {
        this.api().sendSignChange(p0, p1);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.util.List p1, org.bukkit.DyeColor p2, boolean p3) {
        this.api().sendSignChange(p0, p1, p2, p3);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.util.List p1, boolean p2) {
        this.api().sendSignChange(p0, p1, p2);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.lang.String[] p1, org.bukkit.DyeColor p2) {
        this.api().sendSignChange(p0, p1, p2);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.lang.String[] p1, org.bukkit.DyeColor p2, boolean p3) {
        this.api().sendSignChange(p0, p1, p2, p3);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.util.List p1, org.bukkit.DyeColor p2) {
        this.api().sendSignChange(p0, p1, p2);
    }

    @Override public void sendSignChange(org.bukkit.Location p0, java.util.List p1) {
        this.api().sendSignChange(p0, p1);
    }

    @Override public void setPlayerListFooter(java.lang.String p0) {
        this.api().setPlayerListFooter(p0);
    }

    @Override public java.lang.String getPlayerListFooter() {
        return this.api().getPlayerListFooter();
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1, java.lang.String p2, boolean p3) {
        this.api().setResourcePack(p0, p1, p2, p3);
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1, net.kyori.adventure.text.Component p2, boolean p3) {
        this.api().setResourcePack(p0, p1, p2, p3);
    }

    @Override public void setResourcePack(java.util.UUID p0, java.lang.String p1, byte[] p2, java.lang.String p3, boolean p4) {
        this.api().setResourcePack(p0, p1, p2, p3, p4);
    }

    @Override public void setResourcePack(java.util.UUID p0, java.lang.String p1, byte[] p2, net.kyori.adventure.text.Component p3, boolean p4) {
        this.api().setResourcePack(p0, p1, p2, p3, p4);
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1) {
        this.api().setResourcePack(p0, p1);
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1, java.lang.String p2) {
        this.api().setResourcePack(p0, p1, p2);
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1, net.kyori.adventure.text.Component p2) {
        this.api().setResourcePack(p0, p1, p2);
    }

    @Override public void setResourcePack(java.lang.String p0, byte[] p1, boolean p2) {
        this.api().setResourcePack(p0, p1, p2);
    }

    @Override public void setResourcePack(java.lang.String p0, java.lang.String p1, boolean p2, net.kyori.adventure.text.Component p3) {
        this.api().setResourcePack(p0, p1, p2, p3);
    }

    @Override public void setResourcePack(java.util.UUID p0, java.lang.String p1, java.lang.String p2, net.kyori.adventure.text.Component p3, boolean p4) {
        this.api().setResourcePack(p0, p1, p2, p3, p4);
    }

    @Override public void setResourcePack(java.lang.String p0, java.lang.String p1) {
        this.api().setResourcePack(p0, p1);
    }

    @Override public void setResourcePack(java.lang.String p0, java.lang.String p1, boolean p2) {
        this.api().setResourcePack(p0, p1, p2);
    }

    @Override public void setResourcePack(java.lang.String p0) {
        this.api().setResourcePack(p0);
    }

    @Override public org.bukkit.Location getCompassTarget() {
        return this.api().getCompassTarget();
    }

    @Override public void sendBlockDamage(org.bukkit.Location p0, float p1, int p2) {
        this.api().sendBlockDamage(p0, p1, p2);
    }

    @Override public void sendBlockDamage(org.bukkit.Location p0, float p1) {
        this.api().sendBlockDamage(p0, p1);
    }

    @Override public void sendBlockDamage(org.bukkit.Location p0, float p1, org.bukkit.entity.Entity p2) {
        this.api().sendBlockDamage(p0, p1, p2);
    }

    @Override public java.util.concurrent.CompletableFuture retrieveCookie(org.bukkit.NamespacedKey p0) {
        return this.api().retrieveCookie(p0);
    }

    @Override public boolean isSprinting() {
        return this.api().isSprinting();
    }

    @Override public void setSneaking(boolean p0) {
        this.api().setSneaking(p0);
    }

    @Override public void storeCookie(org.bukkit.NamespacedKey p0, byte[] p1) {
        this.api().storeCookie(p0, p1);
    }

    @Override public boolean isTransferred() {
        return this.api().isTransferred();
    }

    @Override public void sendRawMessage(java.lang.String p0) {
        this.api().sendRawMessage(p0);
    }

    @Override public boolean performCommand(java.lang.String p0) {
        return this.api().performCommand(p0);
    }

    @Override public void setSleepingIgnored(boolean p0) {
        this.api().setSleepingIgnored(p0);
    }

    @Override public boolean isSleepingIgnored() {
        return this.api().isSleepingIgnored();
    }

    @Override public java.net.SocketAddress getSocketAddress() {
        return this.api().getSocketAddress();
    }

    @Override public void setSprinting(boolean p0) {
        this.api().setSprinting(p0);
    }

    @Override public java.util.Collection getEnderPearls() {
        return this.api().getEnderPearls();
    }

    @Override public java.net.InetSocketAddress getHAProxyAddress() {
        return this.api().getHAProxyAddress();
    }

    @Override public org.bukkit.Input getCurrentInput() {
        return this.api().getCurrentInput();
    }

    @Override public int calculateTotalExperiencePoints() {
        return this.api().calculateTotalExperiencePoints();
    }

    @Override public void setExperienceLevelAndProgress(int p0) {
        this.api().setExperienceLevelAndProgress(p0);
    }

    @Override public void addAdditionalChatCompletions(java.util.Collection p0) {
        this.api().addAdditionalChatCompletions(p0);
    }

    @Override public int getExperiencePointsNeededForNextLevel() {
        return this.api().getExperiencePointsNeededForNextLevel();
    }

    @Override public void removeAdditionalChatCompletions(java.util.Collection p0) {
        this.api().removeAdditionalChatCompletions(p0);
    }

    @Override public int getWardenTimeSinceLastWarning() {
        return this.api().getWardenTimeSinceLastWarning();
    }

    @Override public void setWardenTimeSinceLastWarning(int p0) {
        this.api().setWardenTimeSinceLastWarning(p0);
    }

    @Override public void applySkinToPlayerHeadContents(net.kyori.adventure.text.object.PlayerHeadObjectContents.Builder p0) {
        this.api().applySkinToPlayerHeadContents(p0);
    }

    @Override public void sendPotionEffectChangeRemove(org.bukkit.entity.LivingEntity p0, org.bukkit.potion.PotionEffectType p1) {
        this.api().sendPotionEffectChangeRemove(p0, p1);
    }

    @Override public void removeCustomChatCompletions(java.util.Collection p0) {
        this.api().removeCustomChatCompletions(p0);
    }

    @Override public boolean sleep(org.bukkit.Location p0, boolean p1) {
        return this.api().sleep(p0, p1);
    }

    @Override public boolean isBlocking() {
        return this.api().isBlocking();
    }

    @Override public int discoverRecipes(java.util.Collection p0) {
        return this.api().discoverRecipes(p0);
    }

    @Override public void wakeup(boolean p0) {
        this.api().wakeup(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openLoom(org.bukkit.Location p0, boolean p1) {
        return this.api().openLoom(p0, p1);
    }

    @Override public org.bukkit.inventory.InventoryView openAnvil(org.bukkit.Location p0, boolean p1) {
        return this.api().openAnvil(p0, p1);
    }

    @Override public org.bukkit.entity.Item dropItem(int p0, int p1, boolean p2, java.util.function.Consumer p3) {
        return this.api().dropItem(p0, p1, p2, p3);
    }

    @Override public org.bukkit.entity.Item dropItem(org.bukkit.inventory.EquipmentSlot p0, int p1, boolean p2, java.util.function.Consumer p3) {
        return this.api().dropItem(p0, p1, p2, p3);
    }

    @Override public org.bukkit.entity.Item dropItem(org.bukkit.inventory.ItemStack p0) {
        return this.api().dropItem(p0);
    }

    @Override public org.bukkit.entity.Item dropItem(org.bukkit.inventory.ItemStack p0, boolean p1, java.util.function.Consumer p2) {
        return this.api().dropItem(p0, p1, p2);
    }

    @Override public org.bukkit.entity.Item dropItem(int p0) {
        return this.api().dropItem(p0);
    }

    @Override public org.bukkit.entity.Item dropItem(org.bukkit.inventory.EquipmentSlot p0) {
        return this.api().dropItem(p0);
    }

    @Override public org.bukkit.entity.Item dropItem(org.bukkit.inventory.EquipmentSlot p0, int p1) {
        return this.api().dropItem(p0, p1);
    }

    @Override public org.bukkit.entity.Item dropItem(int p0, int p1) {
        return this.api().dropItem(p0, p1);
    }

    @Override public boolean dropItem(boolean p0) {
        return this.api().dropItem(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openMerchant(org.bukkit.inventory.Merchant p0, boolean p1) {
        return this.api().openMerchant(p0, p1);
    }

    @Override public org.bukkit.inventory.InventoryView openMerchant(org.bukkit.entity.Villager p0, boolean p1) {
        return this.api().openMerchant(p0, p1);
    }

    @Override public void closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason p0) {
        this.api().closeInventory(p0);
    }

    @Override public void closeInventory() {
        this.api().closeInventory();
    }

    @Override public void setCooldown(org.bukkit.Material p0, int p1) {
        this.api().setCooldown(p0, p1);
    }

    @Override public void setCooldown(org.bukkit.inventory.ItemStack p0, int p1) {
        this.api().setCooldown(p0, p1);
    }

    @Override public void setCooldown(net.kyori.adventure.key.Key p0, int p1) {
        this.api().setCooldown(p0, p1);
    }

    @Override public org.bukkit.entity.Firework fireworkBoost() {
        return this.api().fireworkBoost();
    }

    @Override public org.bukkit.entity.Firework fireworkBoost(org.bukkit.inventory.ItemStack p0) {
        return this.api().fireworkBoost(p0);
    }

    @Override public org.bukkit.Location getPotentialRespawnLocation() {
        return this.api().getPotentialRespawnLocation();
    }

    @Override public void startRiptideAttack(int p0, float p1, org.bukkit.inventory.ItemStack p2) {
        this.api().startRiptideAttack(p0, p1, p2);
    }

    @Override public int getCooldown(net.kyori.adventure.key.Key p0) {
        return this.api().getCooldown(p0);
    }

    @Override public int getCooldown(org.bukkit.inventory.ItemStack p0) {
        return this.api().getCooldown(p0);
    }

    @Override public int getCooldown(org.bukkit.Material p0) {
        return this.api().getCooldown(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openGrindstone(org.bukkit.Location p0, boolean p1) {
        return this.api().openGrindstone(p0, p1);
    }

    @Override public int getSleepTicks() {
        return this.api().getSleepTicks();
    }

    @Override public org.bukkit.GameMode getGameMode() {
        return this.api().getGameMode();
    }

    @Override public org.bukkit.inventory.InventoryView openSmithingTable(org.bukkit.Location p0, boolean p1) {
        return this.api().openSmithingTable(p0, p1);
    }

    @Override public void setHurtDirection(float p0) {
        this.api().setHurtDirection(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openEnchanting(org.bukkit.Location p0, boolean p1) {
        return this.api().openEnchanting(p0, p1);
    }

    @Override public void setItemInHand(org.bukkit.inventory.ItemStack p0) {
        this.api().setItemInHand(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openWorkbench(org.bukkit.Location p0, boolean p1) {
        return this.api().openWorkbench(p0, p1);
    }

    @Override public org.bukkit.entity.Entity releaseLeftShoulderEntity() {
        return this.api().releaseLeftShoulderEntity();
    }

    @Override public org.bukkit.inventory.ItemStack getItemInHand() {
        return this.api().getItemInHand();
    }

    @Override public org.bukkit.entity.Entity getShoulderEntityLeft() {
        return this.api().getShoulderEntityLeft();
    }

    @Override public void setShoulderEntityLeft(org.bukkit.entity.Entity p0) {
        this.api().setShoulderEntityLeft(p0);
    }

    @Override public void setShoulderEntityRight(org.bukkit.entity.Entity p0) {
        this.api().setShoulderEntityRight(p0);
    }

    @Override public float getExhaustion() {
        return this.api().getExhaustion();
    }

    @Override public org.bukkit.entity.Entity getShoulderEntityRight() {
        return this.api().getShoulderEntityRight();
    }

    @Override public void setExhaustion(float p0) {
        this.api().setExhaustion(p0);
    }

    @Override public int getEnchantmentSeed() {
        return this.api().getEnchantmentSeed();
    }

    @Override public org.bukkit.inventory.InventoryView openStonecutter(org.bukkit.Location p0, boolean p1) {
        return this.api().openStonecutter(p0, p1);
    }

    @Override public void setEnchantmentSeed(int p0) {
        this.api().setEnchantmentSeed(p0);
    }

    @Override public org.bukkit.inventory.ItemStack getItemOnCursor() {
        return this.api().getItemOnCursor();
    }

    @Override public int undiscoverRecipes(java.util.Collection p0) {
        return this.api().undiscoverRecipes(p0);
    }

    @Override public void setGameMode(org.bukkit.GameMode p0) {
        this.api().setGameMode(p0);
    }

    @Override public boolean isHandRaised() {
        return this.api().isHandRaised();
    }

    @Override public org.bukkit.Location getPotentialBedLocation() {
        return this.api().getPotentialBedLocation();
    }

    @Override public org.bukkit.entity.Entity releaseRightShoulderEntity() {
        return this.api().releaseRightShoulderEntity();
    }

    @Override public boolean undiscoverRecipe(org.bukkit.NamespacedKey p0) {
        return this.api().undiscoverRecipe(p0);
    }

    @Override public org.bukkit.inventory.InventoryView openCartographyTable(org.bukkit.Location p0, boolean p1) {
        return this.api().openCartographyTable(p0, p1);
    }

    @Override public org.bukkit.Location getBedLocation() {
        return this.api().getBedLocation();
    }

    @Override public boolean isDeeplySleeping() {
        return this.api().isDeeplySleeping();
    }

    @Override public void setSaturation(float p0) {
        this.api().setSaturation(p0);
    }

    @Override public void setFoodLevel(int p0) {
        this.api().setFoodLevel(p0);
    }

    @Override public boolean hasDiscoveredRecipe(org.bukkit.NamespacedKey p0) {
        return this.api().hasDiscoveredRecipe(p0);
    }

    @Override public boolean canCriticalAttack(org.bukkit.entity.Entity p0) {
        return this.api().canCriticalAttack(p0);
    }

    @Override public java.util.Set getDiscoveredRecipes() {
        return this.api().getDiscoveredRecipes();
    }

    @Override public int getSaturatedRegenRate() {
        return this.api().getSaturatedRegenRate();
    }

    @Override public org.bukkit.inventory.MainHand getMainHand() {
        return this.api().getMainHand();
    }

    @Override public void setSaturatedRegenRate(int p0) {
        this.api().setSaturatedRegenRate(p0);
    }

    @Override public boolean setWindowProperty(org.bukkit.inventory.InventoryView.Property p0, int p1) {
        return this.api().setWindowProperty(p0, p1);
    }

    @Override public org.bukkit.inventory.EntityEquipment getEquipment() {
        return this.api().getEquipment();
    }

    @Override public org.bukkit.inventory.InventoryView getOpenInventory() {
        return this.api().getOpenInventory();
    }

    @Override public void setItemOnCursor(org.bukkit.inventory.ItemStack p0) {
        this.api().setItemOnCursor(p0);
    }

    @Override public float getAttackCooldown() {
        return this.api().getAttackCooldown();
    }

    @Override public int getUnsaturatedRegenRate() {
        return this.api().getUnsaturatedRegenRate();
    }

    @Override public void setUnsaturatedRegenRate(int p0) {
        this.api().setUnsaturatedRegenRate(p0);
    }

    @Override public int getFoodLevel() {
        return this.api().getFoodLevel();
    }

    @Override public float getSaturation() {
        return this.api().getSaturation();
    }

    @Override public boolean hasCooldown(org.bukkit.Material p0) {
        return this.api().hasCooldown(p0);
    }

    @Override public boolean hasCooldown(org.bukkit.inventory.ItemStack p0) {
        return this.api().hasCooldown(p0);
    }

    @Override public org.bukkit.inventory.PlayerInventory getInventory() {
        return this.api().getInventory();
    }

    @Override public boolean discoverRecipe(org.bukkit.NamespacedKey p0) {
        return this.api().discoverRecipe(p0);
    }

    @Override public int getStarvationRate() {
        return this.api().getStarvationRate();
    }

    @Override public org.bukkit.inventory.Inventory getEnderChest() {
        return this.api().getEnderChest();
    }

    @Override public org.bukkit.inventory.InventoryView openInventory(org.bukkit.inventory.Inventory p0) {
        return this.api().openInventory(p0);
    }

    @Override public void openInventory(org.bukkit.inventory.InventoryView p0) {
        this.api().openInventory(p0);
    }

    @Override public void setStarvationRate(int p0) {
        this.api().setStarvationRate(p0);
    }

    @Override public int getExpToLevel() {
        return this.api().getExpToLevel();
    }

    @Override public org.bukkit.entity.FishHook getFishHook() {
        return this.api().getFishHook();
    }

    @Override public org.bukkit.Location getLastDeathLocation() {
        return this.api().getLastDeathLocation();
    }

    @Override public void setLastDeathLocation(org.bukkit.Location p0) {
        this.api().setLastDeathLocation(p0);
    }

    @Override public void setMemory(org.bukkit.entity.memory.MemoryKey p0, java.lang.Object p1) {
        this.api().setMemory(p0, p1);
    }

    @Override public boolean isGliding() {
        return this.api().isGliding();
    }

    @Override public org.bukkit.Sound getFallDamageSoundBig() {
        return this.api().getFallDamageSoundBig();
    }

    @Override public void setArrowsStuck(int p0) {
        this.api().setArrowsStuck(p0);
    }

    @Override public boolean canBreatheUnderwater() {
        return this.api().canBreatheUnderwater();
    }

    @Override public org.bukkit.Sound getDrinkingSound(org.bukkit.inventory.ItemStack p0) {
        return this.api().getDrinkingSound(p0);
    }

    @Override public void setShieldBlockingDelay(int p0) {
        this.api().setShieldBlockingDelay(p0);
    }

    @Override public io.papermc.paper.world.damagesource.CombatTracker getCombatTracker() {
        return this.api().getCombatTracker();
    }

    @Override public void setWaypointColor(org.bukkit.Color p0) {
        this.api().setWaypointColor(p0);
    }

    @Override public int getHandRaisedTime() {
        return this.api().getHandRaisedTime();
    }

    @Override public org.bukkit.inventory.ItemStack damageItemStack(org.bukkit.inventory.ItemStack p0, int p1) {
        return this.api().damageItemStack(p0, p1);
    }

    @Override public void damageItemStack(org.bukkit.inventory.EquipmentSlot p0, int p1) {
        this.api().damageItemStack(p0, p1);
    }

    @Override public net.kyori.adventure.key.Key getWaypointStyle() {
        return this.api().getWaypointStyle();
    }

    @Override public int getShieldBlockingDelay() {
        return this.api().getShieldBlockingDelay();
    }

    @Override public int getItemUseRemainingTime() {
        return this.api().getItemUseRemainingTime();
    }

    @Override public void setActiveItemRemainingTime(int p0) {
        this.api().setActiveItemRemainingTime(p0);
    }

    @Override public org.bukkit.inventory.EquipmentSlot getHandRaised() {
        return this.api().getHandRaised();
    }

    @Override public void completeUsingActiveItem() {
        this.api().completeUsingActiveItem();
    }

    @Override public float getHurtDirection() {
        return this.api().getHurtDirection();
    }

    @Override public void startUsingItem(org.bukkit.inventory.EquipmentSlot p0) {
        this.api().startUsingItem(p0);
    }

    @Override public int getArrowsStuck() {
        return this.api().getArrowsStuck();
    }

    @Override public float getForwardsMovement() {
        return this.api().getForwardsMovement();
    }

    @Override public void broadcastSlotBreak(org.bukkit.inventory.EquipmentSlot p0, java.util.Collection p1) {
        this.api().broadcastSlotBreak(p0, p1);
    }

    @Override public void broadcastSlotBreak(org.bukkit.inventory.EquipmentSlot p0) {
        this.api().broadcastSlotBreak(p0);
    }

    @Override public boolean canUseEquipmentSlot(org.bukkit.inventory.EquipmentSlot p0) {
        return this.api().canUseEquipmentSlot(p0);
    }

    @Override public float getUpwardsMovement() {
        return this.api().getUpwardsMovement();
    }

    @Override public void setWaypointStyle(net.kyori.adventure.key.Key p0) {
        this.api().setWaypointStyle(p0);
    }

    @Override public float getSidewaysMovement() {
        return this.api().getSidewaysMovement();
    }

    @Override public org.bukkit.Color getWaypointColor() {
        return this.api().getWaypointColor();
    }

    @Override public org.bukkit.inventory.ItemStack getActiveItem() {
        return this.api().getActiveItem();
    }

    @Override public void clearActiveItem() {
        this.api().clearActiveItem();
    }

    @Override public org.bukkit.Sound getEatingSound(org.bukkit.inventory.ItemStack p0) {
        return this.api().getEatingSound(p0);
    }

    @Override public org.bukkit.entity.EntityCategory getCategory() {
        return this.api().getCategory();
    }

    @Override public int getMaximumAir() {
        return this.api().getMaximumAir();
    }

    @Override public void setBeeStingersInBody(int p0) {
        this.api().setBeeStingersInBody(p0);
    }

    @Override public int getNextBeeStingerRemoval() {
        return this.api().getNextBeeStingerRemoval();
    }

    @Override public org.bukkit.block.Block getTargetBlockExact(int p0, org.bukkit.FluidCollisionMode p1) {
        return this.api().getTargetBlockExact(p0, p1);
    }

    @Override public org.bukkit.block.Block getTargetBlockExact(int p0) {
        return this.api().getTargetBlockExact(p0);
    }

    @Override public double getLastDamage() {
        return this.api().getLastDamage();
    }

    @Override public org.bukkit.potion.PotionEffect getPotionEffect(org.bukkit.potion.PotionEffectType p0) {
        return this.api().getPotionEffect(p0);
    }

    @Override public void removePotionEffect(org.bukkit.potion.PotionEffectType p0) {
        this.api().removePotionEffect(p0);
    }

    @Override public void setArrowCooldown(int p0) {
        this.api().setArrowCooldown(p0);
    }

    @Override public int getActiveItemRemainingTime() {
        return this.api().getActiveItemRemainingTime();
    }

    @Override public java.util.Collection getActivePotionEffects() {
        return this.api().getActivePotionEffects();
    }

    @Override public org.bukkit.block.Block getTargetBlock(int p0) {
        return this.api().getTargetBlock(p0);
    }

    @Override public org.bukkit.block.Block getTargetBlock(int p0, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode p1) {
        return this.api().getTargetBlock(p0, p1);
    }

    @Override public org.bukkit.block.Block getTargetBlock(java.util.Set p0, int p1) {
        return this.api().getTargetBlock(p0, p1);
    }

    @Override public void swingMainHand() {
        this.api().swingMainHand();
    }

    @Override public boolean clearActivePotionEffects() {
        return this.api().clearActivePotionEffects();
    }

    @Override public boolean hasLineOfSight(org.bukkit.Location p0) {
        return this.api().hasLineOfSight(p0);
    }

    @Override public boolean hasLineOfSight(org.bukkit.entity.Entity p0) {
        return this.api().hasLineOfSight(p0);
    }

    @Override public boolean hasActiveItem() {
        return this.api().hasActiveItem();
    }

    @Override public int getBeeStingersInBody() {
        return this.api().getBeeStingersInBody();
    }

    @Override public boolean addPotionEffects(java.util.Collection p0) {
        return this.api().addPotionEffects(p0);
    }

    @Override public boolean getRemoveWhenFarAway() {
        return this.api().getRemoveWhenFarAway();
    }

    @Override public void setRemoveWhenFarAway(boolean p0) {
        this.api().setRemoveWhenFarAway(p0);
    }

    @Override public void setBeeStingerCooldown(int p0) {
        this.api().setBeeStingerCooldown(p0);
    }

    @Override public org.bukkit.inventory.EquipmentSlot getActiveItemHand() {
        return this.api().getActiveItemHand();
    }

    @Override public void swingOffHand() {
        this.api().swingOffHand();
    }

    @Override public com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int p0, boolean p1) {
        return this.api().getTargetEntityInfo(p0, p1);
    }

    @Override public com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int p0) {
        return this.api().getTargetEntityInfo(p0);
    }

    @Override public java.util.List getLastTwoTargetBlocks(java.util.Set p0, int p1) {
        return this.api().getLastTwoTargetBlocks(p0, p1);
    }

    @Override public int getItemInUseTicks() {
        return this.api().getItemInUseTicks();
    }

    @Override public com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int p0) {
        return this.api().getTargetBlockInfo(p0);
    }

    @Override public com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int p0, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode p1) {
        return this.api().getTargetBlockInfo(p0, p1);
    }

    @Override public double getEyeHeight(boolean p0) {
        return this.api().getEyeHeight(p0);
    }

    @Override public double getEyeHeight() {
        return this.api().getEyeHeight();
    }

    @Override public void setRemainingAir(int p0) {
        this.api().setRemainingAir(p0);
    }

    @Override public void setMaximumAir(int p0) {
        this.api().setMaximumAir(p0);
    }

    @Override public org.bukkit.util.RayTraceResult rayTraceEntities(int p0, boolean p1) {
        return this.api().rayTraceEntities(p0, p1);
    }

    @Override public org.bukkit.util.RayTraceResult rayTraceEntities(int p0) {
        return this.api().rayTraceEntities(p0);
    }

    @Override public void setItemInUseTicks(int p0) {
        this.api().setItemInUseTicks(p0);
    }

    @Override public void playPickupItemAnimation(org.bukkit.entity.Item p0, int p1) {
        this.api().playPickupItemAnimation(p0, p1);
    }

    @Override public void playPickupItemAnimation(org.bukkit.entity.Item p0) {
        this.api().playPickupItemAnimation(p0);
    }

    @Override public void setLastDamage(double p0) {
        this.api().setLastDamage(p0);
    }

    @Override public void setNoDamageTicks(int p0) {
        this.api().setNoDamageTicks(p0);
    }

    @Override public java.util.List getLineOfSight(java.util.Set p0, int p1) {
        return this.api().getLineOfSight(p0, p1);
    }

    @Override public org.bukkit.entity.Entity getTargetEntity(int p0, boolean p1) {
        return this.api().getTargetEntity(p0, p1);
    }

    @Override public org.bukkit.entity.Entity getTargetEntity(int p0) {
        return this.api().getTargetEntity(p0);
    }

    @Override public boolean addPotionEffect(org.bukkit.potion.PotionEffect p0, boolean p1) {
        return this.api().addPotionEffect(p0, p1);
    }

    @Override public boolean addPotionEffect(org.bukkit.potion.PotionEffect p0) {
        return this.api().addPotionEffect(p0);
    }

    @Override public org.bukkit.Location getEyeLocation() {
        return this.api().getEyeLocation();
    }

    @Override public int getRemainingAir() {
        return this.api().getRemainingAir();
    }

    @Override public org.bukkit.util.RayTraceResult rayTraceBlocks(double p0) {
        return this.api().rayTraceBlocks(p0);
    }

    @Override public org.bukkit.util.RayTraceResult rayTraceBlocks(double p0, org.bukkit.FluidCollisionMode p1) {
        return this.api().rayTraceBlocks(p0, p1);
    }

    @Override public org.bukkit.block.BlockFace getTargetBlockFace(int p0, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode p1) {
        return this.api().getTargetBlockFace(p0, p1);
    }

    @Override public org.bukkit.block.BlockFace getTargetBlockFace(int p0) {
        return this.api().getTargetBlockFace(p0);
    }

    @Override public org.bukkit.block.BlockFace getTargetBlockFace(int p0, org.bukkit.FluidCollisionMode p1) {
        return this.api().getTargetBlockFace(p0, p1);
    }

    @Override public void setNextArrowRemoval(int p0) {
        this.api().setNextArrowRemoval(p0);
    }

    @Override public int getNextArrowRemoval() {
        return this.api().getNextArrowRemoval();
    }

    @Override public int getBeeStingerCooldown() {
        return this.api().getBeeStingerCooldown();
    }

    @Override public int getArrowsInBody() {
        return this.api().getArrowsInBody();
    }

    @Override public void setArrowsInBody(int p0, boolean p1) {
        this.api().setArrowsInBody(p0, p1);
    }

    @Override public void setArrowsInBody(int p0) {
        this.api().setArrowsInBody(p0);
    }

    @Override public int getActiveItemUsedTime() {
        return this.api().getActiveItemUsedTime();
    }

    @Override public int getArrowCooldown() {
        return this.api().getArrowCooldown();
    }

    @Override public org.bukkit.inventory.ItemStack getItemInUse() {
        return this.api().getItemInUse();
    }

    @Override public int getMaximumNoDamageTicks() {
        return this.api().getMaximumNoDamageTicks();
    }

    @Override public void setMaximumNoDamageTicks(int p0) {
        this.api().setMaximumNoDamageTicks(p0);
    }

    @Override public int getNoActionTicks() {
        return this.api().getNoActionTicks();
    }

    @Override public void setNoActionTicks(int p0) {
        this.api().setNoActionTicks(p0);
    }

    @Override public int getNoDamageTicks() {
        return this.api().getNoDamageTicks();
    }

    @Override public boolean hasPotionEffect(org.bukkit.potion.PotionEffectType p0) {
        return this.api().hasPotionEffect(p0);
    }

    @Override public void setNextBeeStingerRemoval(int p0) {
        this.api().setNextBeeStingerRemoval(p0);
    }

    @Override public float getSoundVolume() {
        return this.api().getSoundVolume();
    }

    @Override public org.bukkit.Sound getDeathSound() {
        return this.api().getDeathSound();
    }

    @Override public org.bukkit.Sound getFallDamageSound(int p0) {
        return this.api().getFallDamageSound(p0);
    }

    @Override public org.bukkit.Sound getHurtSound() {
        return this.api().getHurtSound();
    }

    @Override public org.bukkit.Sound getHurtSound(org.bukkit.damage.DamageSource p0) {
        return this.api().getHurtSound(p0);
    }

    @Override public float getSoundPitch() {
        return this.api().getSoundPitch();
    }

    @Override public org.bukkit.Sound getFallDamageSoundSmall() {
        return this.api().getFallDamageSoundSmall();
    }

    @Override public boolean setLeashHolder(org.bukkit.entity.Entity p0) {
        return this.api().setLeashHolder(p0);
    }

    @Override public boolean isRiptiding() {
        return this.api().isRiptiding();
    }

    @Override public boolean getCanPickupItems() {
        return this.api().getCanPickupItems();
    }

    @Override public void setRiptiding(boolean p0) {
        this.api().setRiptiding(p0);
    }

    @Override public boolean isCollidable() {
        return this.api().isCollidable();
    }

    @Override public void playHurtAnimation(float p0) {
        this.api().playHurtAnimation(p0);
    }

    @Override public java.util.Set getCollidableExemptions() {
        return this.api().getCollidableExemptions();
    }

    @Override public void setSwimming(boolean p0) {
        this.api().setSwimming(p0);
    }

    @Override public void setCollidable(boolean p0) {
        this.api().setCollidable(p0);
    }

    @Override public void setCanPickupItems(boolean p0) {
        this.api().setCanPickupItems(p0);
    }

    @Override public org.bukkit.entity.Entity getLeashHolder() {
        return this.api().getLeashHolder();
    }

    @Override public org.bukkit.entity.Player getKiller() {
        return this.api().getKiller();
    }

    @Override public boolean isJumping() {
        return this.api().isJumping();
    }

    @Override public void setGliding(boolean p0) {
        this.api().setGliding(p0);
    }

    @Override public void setBodyYaw(float p0) {
        this.api().setBodyYaw(p0);
    }

    @Override public java.lang.Object getMemory(org.bukkit.entity.memory.MemoryKey p0) {
        return this.api().getMemory(p0);
    }

    @Override public boolean isLeashed() {
        return this.api().isLeashed();
    }

    @Override public void knockback(double p0, double p1, double p2) {
        this.api().knockback(p0, p1, p2);
    }

    @Override public boolean isClimbing() {
        return this.api().isClimbing();
    }

    @Override public void setJumping(boolean p0) {
        this.api().setJumping(p0);
    }

    @Override public boolean isSwimming() {
        return this.api().isSwimming();
    }

    @Override public float getBodyYaw() {
        return this.api().getBodyYaw();
    }

    @Override public void setKiller(org.bukkit.entity.Player p0) {
        this.api().setKiller(p0);
    }

    @Override public void setAI(boolean p0) {
        this.api().setAI(p0);
    }

    @Override public boolean isSleeping() {
        return this.api().isSleeping();
    }

    @Override public void attack(org.bukkit.entity.Entity p0) {
        this.api().attack(p0);
    }

    @Override public void swingHand(org.bukkit.inventory.EquipmentSlot p0) {
        this.api().swingHand(p0);
    }

    @Override public boolean hasAI() {
        return this.api().hasAI();
    }

    @Override public org.bukkit.attribute.AttributeInstance getAttribute(org.bukkit.attribute.Attribute p0) {
        return this.api().getAttribute(p0);
    }

    @Override public void registerAttribute(org.bukkit.attribute.Attribute p0) {
        this.api().registerAttribute(p0);
    }

    @Override public void kill(org.bukkit.damage.DamageSource p0) {
        this.api().kill(p0);
    }

    @Override public void kill() {
        this.api().kill();
    }

    @Override public void setAbsorptionAmount(double p0) {
        this.api().setAbsorptionAmount(p0);
    }

    @Override public double getMaxHealth() {
        return this.api().getMaxHealth();
    }

    @Override public void resetMaxHealth() {
        this.api().resetMaxHealth();
    }

    @Override public void setMaxHealth(double p0) {
        this.api().setMaxHealth(p0);
    }

    @Override public double getAbsorptionAmount() {
        return this.api().getAbsorptionAmount();
    }

    @Override public double getHealth() {
        return this.api().getHealth();
    }

    @Override public void setHealth(double p0) {
        this.api().setHealth(p0);
    }

    @Override public void damage(double p0, org.bukkit.entity.Entity p1) {
        this.api().damage(p0, p1);
    }

    @Override public void damage(double p0) {
        this.api().damage(p0);
    }

    @Override public void damage(double p0, org.bukkit.damage.DamageSource p1) {
        this.api().damage(p0, p1);
    }

    @Override public void heal(double p0) {
        this.api().heal(p0);
    }

    @Override public void heal(double p0, org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason p1) {
        this.api().heal(p0, p1);
    }

    @Override public void remove() {
        this.api().remove();
    }

    @Override public org.bukkit.entity.Entity copy(org.bukkit.Location p0) {
        return this.api().copy(p0);
    }

    @Override public org.bukkit.entity.Entity copy() {
        return this.api().copy();
    }

    @Override public boolean isEmpty() {
        return this.api().isEmpty();
    }

    @Override public org.bukkit.Location getLocation(org.bukkit.Location p0) {
        return this.api().getLocation(p0);
    }

    @Override public org.bukkit.Location getLocation() {
        return this.api().getLocation();
    }

    @Override public org.bukkit.entity.EntityType getType() {
        return this.api().getType();
    }

    @Override public boolean isFrozen() {
        return this.api().isFrozen();
    }

    @Override public boolean isValid() {
        return this.api().isValid();
    }

    @Override public double getX() {
        return this.api().getX();
    }

    @Override public double getY() {
        return this.api().getY();
    }

    @Override public double getZ() {
        return this.api().getZ();
    }

    @Override public void playEffect(org.bukkit.EntityEffect p0) {
        this.api().playEffect(p0);
    }

    @Override public org.bukkit.Server getServer() {
        return this.api().getServer();
    }

    @Override public void lookAt(double p0, double p1, double p2, io.papermc.paper.entity.LookAnchor p3) {
        this.api().lookAt(p0, p1, p2, p3);
    }

    @Override public void lookAt(io.papermc.paper.math.Position p0, io.papermc.paper.entity.LookAnchor p1) {
        this.api().lookAt(p0, p1);
    }

    @Override public java.util.UUID getUniqueId() {
        return this.api().getUniqueId();
    }

    @Override public int getEntityId() {
        return this.api().getEntityId();
    }

    @Override public java.util.concurrent.CompletableFuture teleportAsync(org.bukkit.Location p0) {
        return this.api().teleportAsync(p0);
    }

    @Override public java.util.concurrent.CompletableFuture teleportAsync(org.bukkit.Location p0, io.papermc.paper.entity.TeleportFlag[] p1) {
        return this.api().teleportAsync(p0, p1);
    }

    @Override public java.util.concurrent.CompletableFuture teleportAsync(org.bukkit.Location p0, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause p1, io.papermc.paper.entity.TeleportFlag[] p2) {
        return this.api().teleportAsync(p0, p1, p2);
    }

    @Override public java.util.concurrent.CompletableFuture teleportAsync(org.bukkit.Location p0, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause p1) {
        return this.api().teleportAsync(p0, p1);
    }

    @Override public boolean isInvulnerableTo(org.bukkit.damage.DamageSource p0) {
        return this.api().isInvulnerableTo(p0);
    }

    @Override public boolean isInWaterOrRain() {
        return this.api().isInWaterOrRain();
    }

    @Override public void setVelocity(org.bukkit.util.Vector p0) {
        this.api().setVelocity(p0);
    }

    @Override public boolean setPassenger(org.bukkit.entity.Entity p0) {
        return this.api().setPassenger(p0);
    }

    @Override public void setTicksLived(int p0) {
        this.api().setTicksLived(p0);
    }

    @Override public java.util.List getPassengers() {
        return this.api().getPassengers();
    }

    @Override public void lockFreezeTicks(boolean p0) {
        this.api().lockFreezeTicks(p0);
    }

    @Override public void setInvisible(boolean p0) {
        this.api().setInvisible(p0);
    }

    @Override public org.bukkit.inventory.ItemStack getPickItemStack() {
        return this.api().getPickItemStack();
    }

    @Override public java.util.List getNearbyEntities(double p0, double p1, double p2) {
        return this.api().getNearbyEntities(p0, p1, p2);
    }

    @Override public org.bukkit.SoundCategory getSoundCategory() {
        return this.api().getSoundCategory();
    }

    @Override public float getFallDistance() {
        return this.api().getFallDistance();
    }

    @Override public int getFreezeTicks() {
        return this.api().getFreezeTicks();
    }

    @Override public boolean isPersistent() {
        return this.api().isPersistent();
    }

    @Override public void setVisualFire(boolean p0) {
        this.api().setVisualFire(p0);
    }

    @Override public void setVisualFire(net.kyori.adventure.util.TriState p0) {
        this.api().setVisualFire(p0);
    }

    @Override public org.bukkit.Sound getSwimSplashSound() {
        return this.api().getSwimSplashSound();
    }

    @Override public org.bukkit.Sound getSwimSound() {
        return this.api().getSwimSound();
    }

    @Override public boolean isInsideVehicle() {
        return this.api().isInsideVehicle();
    }

    @Override public void setNoPhysics(boolean p0) {
        this.api().setNoPhysics(p0);
    }

    @Override public void setLastDamageCause(org.bukkit.event.entity.EntityDamageEvent p0) {
        this.api().setLastDamageCause(p0);
    }

    @Override public double getDefaultGravity() {
        return this.api().getDefaultGravity();
    }

    @Override public boolean isMarkedInvulnerable() {
        return this.api().isMarkedInvulnerable();
    }

    @Override public int getPortalCooldown() {
        return this.api().getPortalCooldown();
    }

    @Override public void setInvulnerable(boolean p0) {
        this.api().setInvulnerable(p0);
    }

    @Override public boolean addPassenger(org.bukkit.entity.Entity p0) {
        return this.api().addPassenger(p0);
    }

    @Override public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        return this.api().getPistonMoveReaction();
    }

    @Override public void setFireTicks(int p0) {
        this.api().setFireTicks(p0);
    }

    @Override public io.papermc.paper.entity.RemovalReason getRemovalReason() {
        return this.api().getRemovalReason();
    }

    @Override public void setPersistent(boolean p0) {
        this.api().setPersistent(p0);
    }

    @Override public org.bukkit.event.entity.EntityRemoveEvent.Cause getRemoveEventCause() {
        return this.api().getRemoveEventCause();
    }

    @Override public void setPortalCooldown(int p0) {
        this.api().setPortalCooldown(p0);
    }

    @Override public org.bukkit.event.entity.EntityDamageEvent getLastDamageCause() {
        return this.api().getLastDamageCause();
    }

    @Override public boolean removeScoreboardTag(java.lang.String p0) {
        return this.api().removeScoreboardTag(p0);
    }

    @Override public void setCustomNameVisible(boolean p0) {
        this.api().setCustomNameVisible(p0);
    }

    @Override public net.kyori.adventure.util.TriState getVisualFire() {
        return this.api().getVisualFire();
    }

    @Override public int getMaxFreezeTicks() {
        return this.api().getMaxFreezeTicks();
    }

    @Override public boolean isFreezeTickingLocked() {
        return this.api().isFreezeTickingLocked();
    }

    @Override public int getTicksLived() {
        return this.api().getTicksLived();
    }

    @Override public void setFallDistance(float p0) {
        this.api().setFallDistance(p0);
    }

    @Override public void setVisibleByDefault(boolean p0) {
        this.api().setVisibleByDefault(p0);
    }

    @Override public boolean isVisibleByDefault() {
        return this.api().isVisibleByDefault();
    }

    @Override public boolean removePassenger(org.bukkit.entity.Entity p0) {
        return this.api().removePassenger(p0);
    }

    @Override public void setFreezeTicks(int p0) {
        this.api().setFreezeTicks(p0);
    }

    @Override public boolean hasNoPhysics() {
        return this.api().hasNoPhysics();
    }

    @Override public java.util.Set getTrackedBy() {
        return this.api().getTrackedBy();
    }

    @Override public boolean isInvulnerable() {
        return this.api().isInvulnerable();
    }

    @Override public boolean hasFixedPose() {
        return this.api().hasFixedPose();
    }

    @Override public org.bukkit.entity.SpawnCategory getSpawnCategory() {
        return this.api().getSpawnCategory();
    }

    @Override public org.bukkit.entity.Entity getPassenger() {
        return this.api().getPassenger();
    }

    @Override public org.bukkit.util.Vector getVelocity() {
        return this.api().getVelocity();
    }

    @Override public org.bukkit.util.BoundingBox getBoundingBox() {
        return this.api().getBoundingBox();
    }

    @Override public int getFireTicks() {
        return this.api().getFireTicks();
    }

    @Override public boolean isVisualFire() {
        return this.api().isVisualFire();
    }

    @Override public boolean leaveVehicle() {
        return this.api().leaveVehicle();
    }

    @Override public boolean isTrackedBy(org.bukkit.entity.Player p0) {
        return this.api().isTrackedBy(p0);
    }

    @Override public java.util.Set getScoreboardTags() {
        return this.api().getScoreboardTags();
    }

    @Override public int getMaxFireTicks() {
        return this.api().getMaxFireTicks();
    }

    @Override public boolean addScoreboardTag(java.lang.String p0) {
        return this.api().addScoreboardTag(p0);
    }

    @Override public java.lang.String getAsString() {
        return this.api().getAsString();
    }

    @Override public boolean isCustomNameVisible() {
        return this.api().isCustomNameVisible();
    }

    @Override public boolean isInvisible() {
        return this.api().isInvisible();
    }

    @Override public io.papermc.paper.threadedregions.scheduler.EntityScheduler getScheduler() {
        return this.api().getScheduler();
    }

    @Override public java.util.Map getAdditionalAlliedRules() {
        return this.api().getAdditionalAlliedRules();
    }

    @Override public org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason getEntitySpawnReason() {
        return this.api().getEntitySpawnReason();
    }

    @Override public boolean isInPowderedSnow() {
        return this.api().isInPowderedSnow();
    }

    @Override public boolean isUnderWater() {
        return this.api().isUnderWater();
    }

    @Override public org.bukkit.entity.EntitySnapshot createSnapshot() {
        return this.api().createSnapshot();
    }

    @Override public void broadcastHurtAnimation(java.util.Collection p0) {
        this.api().broadcastHurtAnimation(p0);
    }

    @Override public void addAdditionalAlliedRule(net.kyori.adventure.key.Key p0, java.util.function.Predicate p1) {
        this.api().addAdditionalAlliedRule(p0, p1);
    }

    @Override public java.util.Set getTrackedPlayers() {
        return this.api().getTrackedPlayers();
    }

    @Override public boolean isInWaterOrBubbleColumn() {
        return this.api().isInWaterOrBubbleColumn();
    }

    @Override public net.kyori.adventure.text.Component teamDisplayName() {
        return this.api().teamDisplayName();
    }

    @Override public boolean isInBubbleColumn() {
        return this.api().isInBubbleColumn();
    }

    @Override public boolean fromMobSpawner() {
        return this.api().fromMobSpawner();
    }

    @Override public boolean wouldCollideUsing(org.bukkit.util.BoundingBox p0) {
        return this.api().wouldCollideUsing(p0);
    }

    @Override public void removeAdditionalAlliedRule(net.kyori.adventure.key.Namespaced p0) {
        this.api().removeAdditionalAlliedRule(p0);
    }

    @Override public void removeAdditionalAlliedRule(net.kyori.adventure.key.Key p0) {
        this.api().removeAdditionalAlliedRule(p0);
    }

    @Override public java.lang.String getScoreboardEntryName() {
        return this.api().getScoreboardEntryName();
    }

    @Override public boolean teleport(org.bukkit.Location p0) {
        return this.api().teleport(p0);
    }

    @Override public boolean teleport(org.bukkit.Location p0, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause p1) {
        return this.api().teleport(p0, p1);
    }

    @Override public boolean teleport(org.bukkit.Location p0, io.papermc.paper.entity.TeleportFlag[] p1) {
        return this.api().teleport(p0, p1);
    }

    @Override public boolean teleport(org.bukkit.entity.Entity p0) {
        return this.api().teleport(p0);
    }

    @Override public boolean teleport(org.bukkit.entity.Entity p0, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause p1) {
        return this.api().teleport(p0, p1);
    }

    @Override public boolean teleport(org.bukkit.Location p0, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause p1, io.papermc.paper.entity.TeleportFlag[] p2) {
        return this.api().teleport(p0, p1, p2);
    }

    @Override public boolean isDead() {
        return this.api().isDead();
    }

    @Override public org.bukkit.entity.Entity getVehicle() {
        return this.api().getVehicle();
    }

    @Override public void setGlowing(boolean p0) {
        this.api().setGlowing(p0);
    }

    @Override public void setPose(org.bukkit.entity.Pose p0, boolean p1) {
        this.api().setPose(p0, p1);
    }

    @Override public void setPose(org.bukkit.entity.Pose p0) {
        this.api().setPose(p0);
    }

    @Override public org.bukkit.Chunk getChunk() {
        return this.api().getChunk();
    }

    @Override public double getHeight() {
        return this.api().getHeight();
    }

    @Override public boolean isGlowing() {
        return this.api().isGlowing();
    }

    @Override public boolean spawnAt(org.bukkit.Location p0, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason p1) {
        return this.api().spawnAt(p0, p1);
    }

    @Override public boolean spawnAt(org.bukkit.Location p0) {
        return this.api().spawnAt(p0);
    }

    @Override public boolean isInRain() {
        return this.api().isInRain();
    }

    @Override public org.bukkit.inventory.ItemStack getWeapon() {
        return this.api().getWeapon();
    }

    @Override public boolean isSilent() {
        return this.api().isSilent();
    }

    @Override public void setSilent(boolean p0) {
        this.api().setSilent(p0);
    }

    @Override public org.bukkit.World getWorld() {
        return this.api().getWorld();
    }

    @Override public boolean isInWater() {
        return this.api().isInWater();
    }

    @Override public double getWidth() {
        return this.api().getWidth();
    }

    @Override public boolean eject() {
        return this.api().eject();
    }

    @Override public float getPitch() {
        return this.api().getPitch();
    }

    @Override public float getYaw() {
        return this.api().getYaw();
    }

    @Override public boolean collidesAt(org.bukkit.Location p0) {
        return this.api().collidesAt(p0);
    }

    @Override public double getGravity() {
        return this.api().getGravity();
    }

    @Override public org.bukkit.block.BlockFace getFacing() {
        return this.api().getFacing();
    }

    @Override public boolean isInWorld() {
        return this.api().isInWorld();
    }

    @Override public void setGravity(boolean p0) {
        this.api().setGravity(p0);
    }

    @Override public float getAirDrag() {
        return this.api().getAirDrag();
    }

    @Override public boolean hasGravity() {
        return this.api().hasGravity();
    }

    @Override public boolean isAlliedTo(org.bukkit.entity.Entity p0) {
        return this.api().isAlliedTo(p0);
    }

    @Override public boolean isInLava() {
        return this.api().isInLava();
    }

    @Override public org.bukkit.Location getOrigin() {
        return this.api().getOrigin();
    }

    @Override public org.bukkit.entity.Pose getPose() {
        return this.api().getPose();
    }

    @Override public boolean isTicking() {
        return this.api().isTicking();
    }

    @Override public boolean isInWaterOrRainOrBubbleColumn() {
        return this.api().isInWaterOrRainOrBubbleColumn();
    }

    @Override public org.bukkit.Sound getSwimHighSpeedSplashSound() {
        return this.api().getSwimHighSpeedSplashSound();
    }

    @Override public java.util.List getMetadata(java.lang.String p0) {
        return this.api().getMetadata(p0);
    }

    @Override public void setMetadata(java.lang.String p0, org.bukkit.metadata.MetadataValue p1) {
        this.api().setMetadata(p0, p1);
    }

    @Override public void removeMetadata(java.lang.String p0, org.bukkit.plugin.Plugin p1) {
        this.api().removeMetadata(p0, p1);
    }

    @Override public boolean hasMetadata(java.lang.String p0) {
        return this.api().hasMetadata(p0);
    }

    @Override public net.kyori.adventure.text.Component name() {
        return this.api().name();
    }

    @Override public void sendMessage(net.kyori.adventure.text.Component p0) {
        this.api().sendMessage(p0);
    }

    @Override public void sendMessage(net.kyori.adventure.chat.SignedMessage p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void sendMessage(net.kyori.adventure.text.Component p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void sendMessage(java.lang.String[] p0) {
        this.api().sendMessage(p0);
    }

    @Override public void sendMessage(java.lang.String p0) {
        this.api().sendMessage(p0);
    }

    @Override public void sendMessage(java.util.UUID p0, java.lang.String p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void sendMessage(java.util.UUID p0, java.lang.String[] p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void sendPlainMessage(java.lang.String p0) {
        this.api().sendPlainMessage(p0);
    }

    @Override public void sendRichMessage(java.lang.String p0) {
        this.api().sendRichMessage(p0);
    }

    @Override public void sendRichMessage(java.lang.String p0, net.kyori.adventure.text.minimessage.tag.resolver.TagResolver[] p1) {
        this.api().sendRichMessage(p0, p1);
    }

    @Override public void stopSound(net.kyori.adventure.sound.Sound p0) {
        this.api().stopSound(p0);
    }

    @Override public void stopSound(net.kyori.adventure.sound.SoundStop p0) {
        this.api().stopSound(p0);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0, double p1, double p2, double p3) {
        this.api().playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0) {
        this.api().playSound(p0);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0, net.kyori.adventure.sound.Sound.Emitter p1) {
        this.api().playSound(p0, p1);
    }

    @Override public void showTitle(net.kyori.adventure.title.Title p0) {
        this.api().showTitle(p0);
    }

    @Override public void openBook(net.kyori.adventure.inventory.Book.Builder p0) {
        this.api().openBook(p0);
    }

    @Override public void openBook(net.kyori.adventure.inventory.BookLike p0) {
        this.api().openBook(p0);
    }

    @Override public void openBook(net.kyori.adventure.inventory.Book p0) {
        this.api().openBook(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackInfoLike p0, net.kyori.adventure.resource.ResourcePackInfoLike[] p1) {
        this.api().removeResourcePacks(p0, p1);
    }

    @Override public void removeResourcePacks(java.lang.Iterable p0) {
        this.api().removeResourcePacks(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackRequestLike p0) {
        this.api().removeResourcePacks(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackRequest p0) {
        this.api().removeResourcePacks(p0);
    }

    @Override public void removeResourcePacks(java.util.UUID p0, java.util.UUID[] p1) {
        this.api().removeResourcePacks(p0, p1);
    }

    @Override public void sendActionBar(net.kyori.adventure.text.Component p0) {
        this.api().sendActionBar(p0);
    }

    @Override public void sendActionBar(net.kyori.adventure.text.ComponentLike p0) {
        this.api().sendActionBar(p0);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackInfoLike p0, net.kyori.adventure.resource.ResourcePackInfoLike[] p1) {
        this.api().sendResourcePacks(p0, p1);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackRequest p0) {
        this.api().sendResourcePacks(p0);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackRequestLike p0) {
        this.api().sendResourcePacks(p0);
    }

    @Override public void sendMessage(net.kyori.adventure.text.ComponentLike p0) {
        this.api().sendMessage(p0);
    }

    @Override public void sendMessage(net.kyori.adventure.text.ComponentLike p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api().sendMessage(p0, p1);
    }

    @Override public void deleteMessage(net.kyori.adventure.chat.SignedMessage.Signature p0) {
        this.api().deleteMessage(p0);
    }

    @Override public void deleteMessage(net.kyori.adventure.chat.SignedMessage p0) {
        this.api().deleteMessage(p0);
    }

    @Override public void sendPlayerListFooter(net.kyori.adventure.text.Component p0) {
        this.api().sendPlayerListFooter(p0);
    }

    @Override public void sendPlayerListFooter(net.kyori.adventure.text.ComponentLike p0) {
        this.api().sendPlayerListFooter(p0);
    }

    @Override public net.kyori.adventure.audience.Audience filterAudience(java.util.function.Predicate p0) {
        return this.api().filterAudience(p0);
    }

    @Override public void forEachAudience(java.util.function.Consumer p0) {
        this.api().forEachAudience(p0);
    }

    @Override public void showBossBar(net.kyori.adventure.bossbar.BossBar p0) {
        this.api().showBossBar(p0);
    }

    @Override public void sendPlayerListHeader(net.kyori.adventure.text.ComponentLike p0) {
        this.api().sendPlayerListHeader(p0);
    }

    @Override public void sendPlayerListHeader(net.kyori.adventure.text.Component p0) {
        this.api().sendPlayerListHeader(p0);
    }

    @Override public void sendTitlePart(net.kyori.adventure.title.TitlePart p0, java.lang.Object p1) {
        this.api().sendTitlePart(p0, p1);
    }

    @Override public void hideBossBar(net.kyori.adventure.bossbar.BossBar p0) {
        this.api().hideBossBar(p0);
    }

    @Override public void clearResourcePacks() {
        this.api().clearResourcePacks();
    }

    @Override public void closeDialog() {
        this.api().closeDialog();
    }

    @Override public void clearTitle() {
        this.api().clearTitle();
    }

    @Override public void showDialog(net.kyori.adventure.dialog.DialogLike p0) {
        this.api().showDialog(p0);
    }

    @Override public void sendPlayerListHeaderAndFooter(net.kyori.adventure.text.Component p0, net.kyori.adventure.text.Component p1) {
        this.api().sendPlayerListHeaderAndFooter(p0, p1);
    }

    @Override public void sendPlayerListHeaderAndFooter(net.kyori.adventure.text.ComponentLike p0, net.kyori.adventure.text.ComponentLike p1) {
        this.api().sendPlayerListHeaderAndFooter(p0, p1);
    }

    @Override public java.util.Optional get(net.kyori.adventure.pointer.Pointer p0) {
        return this.api().get(p0);
    }

    @Override public java.lang.Object getOrDefault(net.kyori.adventure.pointer.Pointer p0, java.lang.Object p1) {
        return this.api().getOrDefault(p0, p1);
    }

    @Override public net.kyori.adventure.pointer.Pointers pointers() {
        return this.api().pointers();
    }

    @Override public java.lang.Object getOrDefaultFrom(net.kyori.adventure.pointer.Pointer p0, java.util.function.Supplier p1) {
        return this.api().getOrDefaultFrom(p0, p1);
    }

    @Override public net.kyori.adventure.util.TriState permissionValue(java.lang.String p0) {
        return this.api().permissionValue(p0);
    }

    @Override public net.kyori.adventure.util.TriState permissionValue(org.bukkit.permissions.Permission p0) {
        return this.api().permissionValue(p0);
    }

    @Override public net.kyori.adventure.text.Component customName() {
        return this.api().customName();
    }

    @Override public void customName(net.kyori.adventure.text.Component p0) {
        this.api().customName(p0);
    }

    @Override public void setCustomName(java.lang.String p0) {
        this.api().setCustomName(p0);
    }

    @Override public java.lang.String getCustomName() {
        return this.api().getCustomName();
    }

    @Override public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        return this.api().getPersistentDataContainer();
    }

    @Override public net.kyori.adventure.text.event.HoverEvent asHoverEvent() {
        return this.api().asHoverEvent();
    }

    @Override public net.kyori.adventure.sound.Sound.Source soundSource() {
        return this.api().soundSource();
    }

    @Override public java.lang.Object getData(io.papermc.paper.datacomponent.DataComponentType.Valued p0) {
        return this.api().getData(p0);
    }

    @Override public boolean hasData(io.papermc.paper.datacomponent.DataComponentType p0) {
        return this.api().hasData(p0);
    }

    @Override public java.lang.Object getDataOrDefault(io.papermc.paper.datacomponent.DataComponentType.Valued p0, java.lang.Object p1) {
        return this.api().getDataOrDefault(p0, p1);
    }

    @Override public org.bukkit.entity.Projectile launchProjectile(java.lang.Class p0) {
        return this.api().launchProjectile(p0);
    }

    @Override public org.bukkit.entity.Projectile launchProjectile(java.lang.Class p0, org.bukkit.util.Vector p1) {
        return this.api().launchProjectile(p0, p1);
    }

    @Override public org.bukkit.entity.Projectile launchProjectile(java.lang.Class p0, org.bukkit.util.Vector p1, java.util.function.Consumer p2) {
        return this.api().launchProjectile(p0, p1, p2);
    }

    @Override public net.kyori.adventure.util.TriState getFrictionState() {
        return this.api().getFrictionState();
    }

    @Override public void setFrictionState(net.kyori.adventure.util.TriState p0) {
        this.api().setFrictionState(p0);
    }

    @Override public void sendRawMessage(java.util.UUID p0, java.lang.String p1) {
        this.api().sendRawMessage(p0, p1);
    }

    @Override public boolean isConversing() {
        return this.api().isConversing();
    }

    @Override public void abandonConversation(org.bukkit.conversations.Conversation p0) {
        this.api().abandonConversation(p0);
    }

    @Override public void abandonConversation(org.bukkit.conversations.Conversation p0, org.bukkit.conversations.ConversationAbandonedEvent p1) {
        this.api().abandonConversation(p0, p1);
    }

    @Override public void acceptConversationInput(java.lang.String p0) {
        this.api().acceptConversationInput(p0);
    }

    @Override public boolean beginConversation(org.bukkit.conversations.Conversation p0) {
        return this.api().beginConversation(p0);
    }

    @Override public boolean isConnected() {
        return this.api().isConnected();
    }

    @Override public boolean isOnline() {
        return this.api().isOnline();
    }

    @Override public org.bukkit.entity.Player getPlayer() {
        return this.api().getPlayer();
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.util.Date p1, java.lang.String p2) {
        return this.api().ban(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.time.Instant p1, java.lang.String p2) {
        return this.api().ban(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry ban(java.lang.String p0, java.time.Duration p1, java.lang.String p2) {
        return this.api().ban(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry banPlayer(java.lang.String p0, java.util.Date p1) {
        return this.api().banPlayer(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayer(java.lang.String p0, java.util.Date p1, java.lang.String p2) {
        return this.api().banPlayer(p0, p1, p2);
    }

    @Override public org.bukkit.BanEntry banPlayer(java.lang.String p0) {
        return this.api().banPlayer(p0);
    }

    @Override public org.bukkit.BanEntry banPlayer(java.lang.String p0, java.lang.String p1) {
        return this.api().banPlayer(p0, p1);
    }

    @Override public org.bukkit.BanEntry banPlayer(java.lang.String p0, java.util.Date p1, java.lang.String p2, boolean p3) {
        return this.api().banPlayer(p0, p1, p2, p3);
    }

    @Override public org.bukkit.Location getRespawnLocation(boolean p0) {
        return this.api().getRespawnLocation(p0);
    }

    @Override public boolean isBanned() {
        return this.api().isBanned();
    }

    @Override public void setWhitelisted(boolean p0) {
        this.api().setWhitelisted(p0);
    }

    @Override public long getLastLogin() {
        return this.api().getLastLogin();
    }

    @Override public int getStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1) {
        return this.api().getStatistic(p0, p1);
    }

    @Override public int getStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1) {
        return this.api().getStatistic(p0, p1);
    }

    @Override public int getStatistic(org.bukkit.Statistic p0) {
        return this.api().getStatistic(p0);
    }

    @Override public boolean hasPlayedBefore() {
        return this.api().hasPlayedBefore();
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1) {
        this.api().decrementStatistic(p0, p1);
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1, int p2) {
        this.api().decrementStatistic(p0, p1, p2);
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1) {
        this.api().decrementStatistic(p0, p1);
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1, int p2) {
        this.api().decrementStatistic(p0, p1, p2);
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0) {
        this.api().decrementStatistic(p0);
    }

    @Override public void decrementStatistic(org.bukkit.Statistic p0, int p1) {
        this.api().decrementStatistic(p0, p1);
    }

    @Override public boolean isWhitelisted() {
        return this.api().isWhitelisted();
    }

    @Override public long getFirstPlayed() {
        return this.api().getFirstPlayed();
    }

    @Override public void setStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1, int p2) {
        this.api().setStatistic(p0, p1, p2);
    }

    @Override public void setStatistic(org.bukkit.Statistic p0, int p1) {
        this.api().setStatistic(p0, p1);
    }

    @Override public void setStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1, int p2) {
        this.api().setStatistic(p0, p1, p2);
    }

    @Override public org.bukkit.Location getBedSpawnLocation() {
        return this.api().getBedSpawnLocation();
    }

    @Override public long getLastPlayed() {
        return this.api().getLastPlayed();
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1, int p2) {
        this.api().incrementStatistic(p0, p1, p2);
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1, int p2) {
        this.api().incrementStatistic(p0, p1, p2);
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0) {
        this.api().incrementStatistic(p0);
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0, int p1) {
        this.api().incrementStatistic(p0, p1);
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0, org.bukkit.Material p1) {
        this.api().incrementStatistic(p0, p1);
    }

    @Override public void incrementStatistic(org.bukkit.Statistic p0, org.bukkit.entity.EntityType p1) {
        this.api().incrementStatistic(p0, p1);
    }

    @Override public long getLastSeen() {
        return this.api().getLastSeen();
    }

    @Override public java.util.Map serialize() {
        return this.api().serialize();
    }

    @Override public void sendPluginMessage(org.bukkit.plugin.Plugin p0, java.lang.String p1, byte[] p2) {
        this.api().sendPluginMessage(p0, p1, p2);
    }

    @Override public java.util.Set getListeningPluginChannels() {
        return this.api().getListeningPluginChannels();
    }

    @Override public int getProtocolVersion() {
        return this.api().getProtocolVersion();
    }

    @Override public java.net.InetSocketAddress getVirtualHost() {
        return this.api().getVirtualHost();
    }
}
