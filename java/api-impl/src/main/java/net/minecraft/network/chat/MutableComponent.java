package net.minecraft.network.chat;

import java.util.ArrayList;
import java.util.List;
import net.minecraft.network.chat.contents.objects.ObjectInfo;

/** Изменяемый NMS-компонент: стиль и вложенные siblings. */
public class MutableComponent implements Component {
    private final List<Component> siblings = new ArrayList<>();
    private String text = "";
    private Style style = Style.EMPTY;
    private ObjectInfo object;

    private ComponentContents contents;
    /** Подстановки {@code Component.translatable}; {@code null} — обычный текст. */
    private Object[] arguments;

    public MutableComponent(String text) {
        this.text = text == null ? "" : text;
    }

    /** NMS {@code MutableComponent.create(ComponentContents)} (DecentHolograms). */
    public static MutableComponent create(ComponentContents contents) {
        MutableComponent component = new MutableComponent("");
        component.contents = contents;
        if (contents instanceof net.minecraft.network.chat.contents.PlainTextContents plain) {
            component.text = plain.text();
        }
        return component;
    }

    static MutableComponent translatable(String key, Object... arguments) {
        MutableComponent component = new MutableComponent(key);
        component.arguments = arguments;
        return component;
    }

    /** Подстановки переводимого текста; {@code null} — текст не переводится. */
    public Object[] translationArguments() {
        return this.arguments;
    }

    /** Свой текст без вложенных частей (для переводимого — ключ). */
    public String ownText() {
        return this.text;
    }

    public MutableComponent withColor(int rgb) {
        return this.withStyle(this.getStyle().withColor(rgb));
    }

    public MutableComponent withStyle(java.util.function.UnaryOperator<Style> change) {
        return this.withStyle(change.apply(this.getStyle()));
    }

    public ComponentContents getContents() {
        return this.contents;
    }

    public MutableComponent(ObjectInfo object) {
        this.object = object;
        this.text = "";
    }

    @Override
    public Style getStyle() {
        return this.style;
    }

    @Override
    public ObjectInfo objectInfo() {
        return this.object;
    }

    public MutableComponent withStyle(Style style) {
        return this.setStyle(style);
    }

    /** {@code MutableComponent.withStyle(ChatFormatting)} (26.3, ArmorTrim). */
    public MutableComponent withStyle(net.minecraft.ChatFormatting format) {
        return this.withStyle(new net.minecraft.ChatFormatting[] {format});
    }

    public MutableComponent withStyle(net.minecraft.ChatFormatting... formats) {
        Style style = this.getStyle();
        for (net.minecraft.ChatFormatting format : formats) {
            if (format == null) continue;
            if (format.isColor()) {
                style = style.withColor(format);
            } else {
                switch (format) {
                    case BOLD -> style = style.withBold(true);
                    case ITALIC -> style = style.withItalic(true);
                    case UNDERLINE -> style = style.withUnderlined(true);
                    case STRIKETHROUGH -> style = style.withStrikethrough(true);
                    case OBFUSCATED -> style = style.withObfuscated(true);
                    default -> { }
                }
            }
        }
        return this.setStyle(style);
    }

    public MutableComponent setStyle(Style style) {
        this.style = style == null ? Style.EMPTY : style;
        return this;
    }

    public MutableComponent append(Component sibling) {
        if (sibling != null) {
            this.siblings.add(sibling);
        }
        return this;
    }

    public List<Component> getSiblings() {
        return this.siblings;
    }

    @Override
    public String getString() {
        StringBuilder out = new StringBuilder(this.text);
        for (Component sibling : this.siblings) {
            out.append(sibling.getString());
        }
        return out.toString();
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof MutableComponent that
                && java.util.Objects.equals(this.text, that.text)
                && java.util.Objects.equals(this.siblings, that.siblings)
                && java.util.Objects.equals(this.style, that.style)
                && java.util.Objects.equals(this.object, that.object)
                && java.util.Objects.equals(this.contents, that.contents)
                && java.util.Arrays.equals(this.arguments, that.arguments);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.text, this.siblings, this.style, this.object, this.contents, java.util.Arrays.hashCode(this.arguments));
    }
}
