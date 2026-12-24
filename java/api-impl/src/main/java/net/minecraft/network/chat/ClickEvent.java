package net.minecraft.network.chat;

/** NMS {@code ClickEvent}: действие по нажатию на текст. */
public interface ClickEvent {
    record OpenUrl(java.net.URI uri) implements ClickEvent {
    }

    record RunCommand(String command) implements ClickEvent {
    }

    record SuggestCommand(String command) implements ClickEvent {
    }

    record ChangePage(int page) implements ClickEvent {
    }

    record CopyToClipboard(String value) implements ClickEvent {
    }
}
