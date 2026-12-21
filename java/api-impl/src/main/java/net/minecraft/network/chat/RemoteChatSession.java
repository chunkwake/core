package net.minecraft.network.chat;

import net.minecraft.network.codec.StreamCodec;

/** NMS {@code RemoteChatSession} (+ Data) для PlayerInfoUpdate. */
public class RemoteChatSession {
    public static final class Data {
        public static final StreamCodec<Data> STREAM_CODEC = StreamCodec.unit(null);

        private final java.util.UUID sessionId;

        public Data(java.util.UUID sessionId) {
            this.sessionId = sessionId;
        }

        public java.util.UUID sessionId() {
            return this.sessionId;
        }
    }
}
