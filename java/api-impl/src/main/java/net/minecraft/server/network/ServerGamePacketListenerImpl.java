package net.minecraft.server.network;

/**
 * NMS-слушатель игрового соединения. Наследует {@code connection}
 * от {@link ServerCommonPacketListenerImpl}.
 */
public class ServerGamePacketListenerImpl extends ServerCommonPacketListenerImpl {
    /** {@code tryPickItem(int)} (CraftEngine). */
    public void tryPickItem(int index) {
    }

    /** {@code tryPickItem(ItemStack)} (1.21.4, CraftEngine). */
    public void tryPickItem(net.minecraft.world.item.ItemStack stack) {
    }

    /** {@code tryPickItem(ItemStack, BlockPos, Direction, int, boolean)} (1.21.5+). */
    public void tryPickItem(net.minecraft.world.item.ItemStack stack,
            net.minecraft.core.BlockPos pos, net.minecraft.core.Direction direction, int slot,
            boolean includeData) {
    }

    /** {@code tryPickItem(ItemStack, BlockPos, Entity, boolean)} (1.21.5+). */
    public void tryPickItem(net.minecraft.world.item.ItemStack stack,
            net.minecraft.core.BlockPos pos, net.minecraft.world.entity.Entity entity,
            boolean includeData) {
    }

    /** {@code handleUseItemOn(ServerboundUseItemOnPacket)} (CraftEngine). */
    public void handleUseItemOn(
            net.minecraft.network.protocol.game.ServerboundUseItemOnPacket packet) {
    }

    /** Алиас, который ищет CraftEngine (getConnection). */
    public net.minecraft.network.Connection connection = super.connection;

    public ServerGamePacketListenerImpl() {
        super();
    }

    public ServerGamePacketListenerImpl(net.minecraft.network.Connection connection) {
        super(connection);
    }

    private org.bukkit.entity.Player player() {
        java.util.UUID owner = this.connection == null ? null : this.connection.owner();
        return owner == null ? null : org.bukkit.Bukkit.getPlayer(owner);
    }

    /** Принимает ли соединение пакеты: игрок ещё на сервере. */
    public boolean isAcceptingMessages() {
        return this.player() != null;
    }

    public void disconnect(net.minecraft.network.chat.Component reason) {
        org.bukkit.entity.Player player = this.player();
        if (player != null) {
            player.kick(dev.chunkwake.bridge.NmsText.adventure(reason));
        }
    }
}
