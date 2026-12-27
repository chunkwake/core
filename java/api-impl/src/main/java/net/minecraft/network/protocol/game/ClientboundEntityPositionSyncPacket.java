package net.minecraft.network.protocol.game;

import net.minecraft.network.protocol.Packet;
import net.minecraft.world.entity.PositionPath;

/** NMS {@code ClientboundEntityPositionSyncPacket} (CraftEngine). */
public class ClientboundEntityPositionSyncPacket implements Packet {
    private int id;
    private PositionPath position;
    private float yRot;
    private float xRot;
    private float yHeadRot;
    private boolean onGround;

    public ClientboundEntityPositionSyncPacket() {
    }

    public ClientboundEntityPositionSyncPacket(int id, PositionPath position, float yRot,
            float xRot, boolean onGround) {
        this(id, position, yRot, xRot, yRot, onGround);
    }

    /** Вид 26.4: отдельный поворот головы. */
    public ClientboundEntityPositionSyncPacket(int id, PositionPath position, float yRot,
            float xRot, float yHeadRot, boolean onGround) {
        this.id = id;
        this.position = position;
        this.yRot = yRot;
        this.xRot = xRot;
        this.yHeadRot = yHeadRot;
        this.onGround = onGround;
    }

    public int getId() { return this.id; }
    public PositionPath getValues() { return this.position; }
    public float getYHeadRot() { return this.yHeadRot; }
    public boolean getOnGround() { return this.onGround; }
}
