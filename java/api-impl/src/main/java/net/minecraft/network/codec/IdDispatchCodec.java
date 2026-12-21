package net.minecraft.network.codec;

import java.util.ArrayList;
import java.util.List;

/** NMS {@code IdDispatchCodec} (CraftEngine). */
public class IdDispatchCodec {
    /** Поле, которое ищет CraftEngine (IdDispatchCodecProxy#getById). */
    public List<Object> byId = new ArrayList<>();

    public IdDispatchCodec() {
    }

    public List<Object> getById(Object id) {
        return this.byId;
    }
}
