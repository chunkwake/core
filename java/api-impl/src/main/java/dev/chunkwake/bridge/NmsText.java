package dev.chunkwake.bridge;

import java.util.Arrays;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.TranslationArgument;
import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.format.TextDecoration;
import net.minecraft.network.chat.ClickEvent;
import net.minecraft.network.chat.HoverEvent;
import net.minecraft.network.chat.MutableComponent;
import net.minecraft.network.chat.Style;

/** Текст Minecraft в текст Adventure: сообщения, которые плагин шлёт через NMS. */
public final class NmsText {
    private NmsText() {
    }

    public static Component adventure(net.minecraft.network.chat.Component text) {
        if (text == null) {
            return Component.empty();
        }
        if (!(text instanceof MutableComponent mutable)) {
            return Component.text(text.getString());
        }
        Object[] arguments = mutable.translationArguments();
        Component out = arguments == null ? Component.text(mutable.ownText())
                : Component.translatable(mutable.ownText()).arguments(Arrays.stream(arguments)
                        .map(NmsText::argument).toList());
        out = style(out, mutable.getStyle());
        for (net.minecraft.network.chat.Component part : mutable.getSiblings()) {
            out = out.append(adventure(part));
        }
        return out;
    }

    private static TranslationArgument argument(Object value) {
        return switch (value) {
            case net.minecraft.network.chat.Component text -> TranslationArgument.component(adventure(text));
            case Number number -> TranslationArgument.numeric(number);
            case null, default -> {
                TextComponent text = Component.text(String.valueOf(value));
                yield TranslationArgument.component(text);
            }
        };
    }

    private static Component style(Component text, Style style) {
        if (style.getColor() != null) {
            text = text.color(TextColor.color(style.getColor().getValue()));
        }
        text = decorate(text, TextDecoration.BOLD, style.getBold());
        text = decorate(text, TextDecoration.ITALIC, style.getItalic());
        text = decorate(text, TextDecoration.UNDERLINED, style.getUnderlined());
        text = decorate(text, TextDecoration.STRIKETHROUGH, style.getStrikethrough());
        text = decorate(text, TextDecoration.OBFUSCATED, style.getObfuscated());
        if (style.getHoverEvent() instanceof HoverEvent.ShowText hover) {
            text = text.hoverEvent(adventure(hover.value()));
        }
        return switch (style.getClickEvent()) {
            case ClickEvent.OpenUrl e -> text.clickEvent(
                    net.kyori.adventure.text.event.ClickEvent.openUrl(e.uri().toString()));
            case ClickEvent.RunCommand e -> text.clickEvent(
                    net.kyori.adventure.text.event.ClickEvent.runCommand(e.command()));
            case ClickEvent.SuggestCommand e -> text.clickEvent(
                    net.kyori.adventure.text.event.ClickEvent.suggestCommand(e.command()));
            case ClickEvent.CopyToClipboard e -> text.clickEvent(
                    net.kyori.adventure.text.event.ClickEvent.copyToClipboard(e.value()));
            case ClickEvent.ChangePage e -> text.clickEvent(
                    net.kyori.adventure.text.event.ClickEvent.changePage(e.page()));
            case null, default -> text;
        };
    }

    private static Component decorate(Component text, TextDecoration decoration, Boolean value) {
        return value == null ? text : text.decoration(decoration, value);
    }
}
