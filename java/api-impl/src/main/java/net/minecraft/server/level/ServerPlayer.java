package net.minecraft.server.level;

import net.minecraft.server.network.ServerGamePacketListenerImpl;

/**
 * Минимальный NMS {@code ServerPlayer}: плагины берут его через
 * {@code CraftPlayer.getHandle()} и читают поле {@code connection}.
 */
public class ServerPlayer extends net.minecraft.world.entity.player.Player {
    /**
     * {@code ServerPlayer.sendSystemMessage(Component)}: используется
     * Simple Voice Chat через рефлексию для сообщений в чат.
     */
    public void sendSystemMessage(net.minecraft.network.chat.Component message) {
        this.sendSystemMessage(message, false);
    }

    public void sendSystemMessage(net.minecraft.network.chat.Component message, boolean overlay) {
        org.bukkit.entity.Player player = this.online();
        if (player == null) {
            return;
        }
        net.kyori.adventure.text.Component text = dev.chunkwake.bridge.NmsText.adventure(message);
        if (overlay) {
            player.sendActionBar(text);
        } else {
            player.sendMessage(text);
        }
    }

    /**
     * Устаревший вариант для старых плагинов: Simple Voice Chat ищет методы
     * по очереди имён и сначала находит {@code IChatBaseComponent} (в 26.3 его
     * уже нет) и ожидает {@code sendSystemMessage(IChatBaseComponent, boolean)}.
     * {@code Component} наследует {@code IChatBaseComponent}, поэтому аргумент
     * подходит к этой перегрузке.
     */
    public void sendSystemMessage(net.minecraft.network.chat.IChatBaseComponent message) {
        this.sendSystemMessage(message, false);
    }

    public void sendSystemMessage(net.minecraft.network.chat.IChatBaseComponent message, boolean overlay) {
        if (message instanceof net.minecraft.network.chat.Component text) {
            this.sendSystemMessage(text, overlay);
        }
    }

    public ServerGamePacketListenerImpl connection;
    /** CraftEngine {@code FieldGetter(name="chunkLoader")}. */
    public Object chunkLoader;
    /** CraftEngine {@code FieldGetter(name="startingToFallPosition")}. */
    public Object startingToFallPosition;
    /** CraftEngine {@code FieldGetter(name="advancements")}. */
    public Object advancements;

    /** {@code ServerPlayer.lookAt(EntityAnchorArgument$Anchor, Vec3)} (CraftEngine). */
    public void lookAt(net.minecraft.commands.arguments.EntityAnchorArgument$Anchor anchor,
            net.minecraft.world.phys.Vec3 position) {
    }

    /** {@code ServerPlayer.lookAt(EntityAnchorArgument$Anchor, Entity, EntityAnchorArgument$Anchor)}. */
    public void lookAt(net.minecraft.commands.arguments.EntityAnchorArgument$Anchor anchor,
            net.minecraft.world.entity.Entity entity,
            net.minecraft.commands.arguments.EntityAnchorArgument$Anchor targetAnchor) {
    }

    public void initMenu(net.minecraft.world.inventory.AbstractContainerMenu menu) {
    }

    public int nextContainerCounter() {
        return 0;
    }

    public void closeContainer() {
    }

    public void closeContainer(org.bukkit.event.inventory.InventoryCloseEvent.Reason reason) {
    }

    public net.minecraft.world.entity.item.ItemEntity drop(net.minecraft.world.item.ItemStack stack,
            boolean dropAround, net.minecraft.util.Prediction prediction, boolean includeThrowerName,
            java.util.function.Consumer<org.bukkit.entity.Item> entityConsumer) {
        return null;
    }

    public net.minecraft.world.entity.item.ItemEntity drop(net.minecraft.world.item.ItemStack stack,
            boolean dropAround, net.minecraft.util.Prediction prediction, boolean includeThrowerName) {
        return null;
    }

    public boolean drop(boolean dropAll) {
        return false;
    }
    /** Поле, которое ищет CraftEngine (ServerPlayerProxy#setGameMode). */
    private net.minecraft.world.level.GameType gameMode = net.minecraft.world.level.GameType.SURVIVAL;

    public ServerPlayer() {
        this.connection = new ServerGamePacketListenerImpl();
    }

    public ServerPlayer(java.util.UUID uuid, String name) {
        super(uuid, name);
        this.connection = new ServerGamePacketListenerImpl(
                dev.chunkwake.bridge.NettyTap.connection(uuid));
    }

    /** {@code ServerPlayer.getBukkitEntity()} (CraftEngine). */
    @Override
    public org.bukkit.craftbukkit.entity.CraftLivingEntity getBukkitEntity() {
        return super.getBukkitEntity();
    }

    /** {@code ServerPlayer.getAdvancements()} (CraftEngine). */
    public Object getAdvancements() {
        return this.advancements;
    }

    private final net.minecraft.server.level.ServerLevel level =
            new net.minecraft.server.level.ServerLevel();

    /** {@code ServerPlayer.level()}: мир, где игрок сейчас. */
    public net.minecraft.server.level.ServerLevel level() {
        org.bukkit.entity.Player player = this.online();
        return player != null && player.getWorld() instanceof org.bukkit.craftbukkit.CraftWorld world
                ? world.getHandle() : this.level;
    }

    /** Этот игрок на сервере; {@code null} — объект создал плагин (NPC). */
    private org.bukkit.entity.Player online() {
        return org.bukkit.Bukkit.getServer() == null ? null : org.bukkit.Bukkit.getPlayer(this.getUUID());
    }

    /** Поле сущности: у игрока на сервере — живое, у созданного плагином — своё. */
    private double coordinate(java.util.function.ToDoubleFunction<org.bukkit.Location> live, double own) {
        org.bukkit.entity.Player player = this.online();
        return player == null ? own : live.applyAsDouble(player.getLocation());
    }

    @Override
    public double getX() {
        return this.coordinate(org.bukkit.Location::getX, super.getX());
    }

    @Override
    public double getY() {
        return this.coordinate(org.bukkit.Location::getY, super.getY());
    }

    @Override
    public double getZ() {
        return this.coordinate(org.bukkit.Location::getZ, super.getZ());
    }

    @Override
    public float getYRot() {
        return (float) this.coordinate(org.bukkit.Location::getYaw, super.getYRot());
    }

    @Override
    public float getXRot() {
        return (float) this.coordinate(org.bukkit.Location::getPitch, super.getXRot());
    }

    @Override
    public boolean isShiftKeyDown() {
        org.bukkit.entity.Player player = this.online();
        return player != null && player.isSneaking();
    }

    @Override
    public boolean isSpectator() {
        org.bukkit.entity.Player player = this.online();
        return player != null && player.getGameMode() == org.bukkit.GameMode.SPECTATOR;
    }

    @Override
    public boolean isInvisible() {
        org.bukkit.entity.Player player = this.online();
        return player != null && player.isInvisible();
    }

    public net.minecraft.world.entity.player.Abilities getAbilities() {
        net.minecraft.world.entity.player.Abilities out = new net.minecraft.world.entity.player.Abilities();
        org.bukkit.entity.Player player = this.online();
        if (player != null) {
            out.flying = player.isFlying();
            out.mayfly = player.getAllowFlight();
            out.instabuild = player.getGameMode() == org.bukkit.GameMode.CREATIVE;
            out.invulnerable = out.instabuild || player.getGameMode() == org.bukkit.GameMode.SPECTATOR;
            out.mayBuild = player.getGameMode() == org.bukkit.GameMode.SURVIVAL || out.instabuild;
            // У Bukkit скорости вдвое больше ванильных.
            out.setFlyingSpeed(player.getFlySpeed() / 2.0F);
            out.setWalkingSpeed(player.getWalkSpeed() / 2.0F);
        }
        return out;
    }

    /** {@code ServerPlayer.teleport(TeleportTransition)}; {@code null} — переход отменили. */
    public ServerPlayer teleport(net.minecraft.world.level.portal.TeleportTransition target) {
        org.bukkit.entity.Player player = this.online();
        if (player == null || !(target.newLevel().getWorld() instanceof org.bukkit.World world)) {
            return null;
        }
        java.util.Set<net.minecraft.world.entity.Relative> relative = target.relatives();
        org.bukkit.Location from = player.getLocation();
        org.bukkit.Location to = new org.bukkit.Location(world,
                target.position().x() + (relative.contains(net.minecraft.world.entity.Relative.X) ? from.getX() : 0),
                target.position().y() + (relative.contains(net.minecraft.world.entity.Relative.Y) ? from.getY() : 0),
                target.position().z() + (relative.contains(net.minecraft.world.entity.Relative.Z) ? from.getZ() : 0),
                target.yRot() + (relative.contains(net.minecraft.world.entity.Relative.Y_ROT) ? from.getYaw() : 0),
                target.xRot() + (relative.contains(net.minecraft.world.entity.Relative.X_ROT) ? from.getPitch() : 0));
        if (!player.teleport(to)) {
            return null;
        }
        target.postTeleportTransition().onTransition(this);
        return this;
    }

    public net.minecraft.core.RegistryAccess registryAccess() {
        return net.minecraft.core.RegistryAccess.EMPTY_REGISTRY_ACCESS();
    }
}
