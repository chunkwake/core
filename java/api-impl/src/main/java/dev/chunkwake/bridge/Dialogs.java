package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import io.papermc.paper.dialog.Dialog;
import io.papermc.paper.registry.data.dialog.ActionButton;
import io.papermc.paper.registry.data.dialog.DialogBase;
import io.papermc.paper.registry.data.dialog.DialogInstancesProvider;
import io.papermc.paper.registry.data.dialog.action.DialogAction;
import io.papermc.paper.registry.data.dialog.action.DialogActionCallback;
import io.papermc.paper.registry.data.dialog.body.DialogBody;
import io.papermc.paper.registry.data.dialog.body.ItemDialogBody;
import io.papermc.paper.registry.data.dialog.body.PlainMessageDialogBody;
import io.papermc.paper.registry.data.dialog.input.BooleanDialogInput;
import io.papermc.paper.registry.data.dialog.input.DialogInput;
import io.papermc.paper.registry.data.dialog.input.NumberRangeDialogInput;
import io.papermc.paper.registry.data.dialog.input.SingleOptionDialogInput;
import io.papermc.paper.registry.data.dialog.input.TextDialogInput;
import io.papermc.paper.registry.data.dialog.type.ConfirmationType;
import io.papermc.paper.registry.data.dialog.type.DialogListType;
import io.papermc.paper.registry.data.dialog.type.DialogType;
import io.papermc.paper.registry.data.dialog.type.MultiActionType;
import io.papermc.paper.registry.data.dialog.type.NoticeType;
import io.papermc.paper.registry.data.dialog.type.ServerLinksType;
import io.papermc.paper.registry.set.RegistryKeySet;
import io.papermc.paper.registry.set.RegistrySet;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Proxy;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.nbt.api.BinaryTagHolder;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.event.ClickCallback;
import net.kyori.adventure.text.event.ClickEvent;
import org.bukkit.inventory.ItemStack;

/**
 * Части диалогов paper-api ({@code DialogInstancesProvider}) и их JSON в виде
 * датапака. Значения — прокси над картой «метод → значение».
 */
public final class Dialogs implements DialogInstancesProvider {

    /** Диалог, собранный {@code Dialog.create}: несёт JSON записи. */
    private record Inline(String json) implements InvocationHandler {
        @Override
        public Object invoke(Object proxy, java.lang.reflect.Method method, Object[] args) throws Throwable {
            return switch (method.getName()) {
                case "hashCode" -> json.hashCode();
                case "equals" -> proxy == args[0];
                case "toString" -> "Dialog" + json;
                default -> {
                    if (method.isDefault() && !method.getName().equals("key")) {
                        yield InvocationHandler.invokeDefault(proxy, method, args);
                    }
                    throw new UnsupportedOperationException("inline dialog has no key");
                }
            };
        }
    }

    static io.papermc.paper.dialog.Dialog inline(String json) {
        return (io.papermc.paper.dialog.Dialog) Proxy.newProxyInstance(Dialogs.class.getClassLoader(),
                new Class<?>[] {io.papermc.paper.dialog.Dialog.class}, new Inline(json));
    }

    /** Что послать ядру для {@code showDialog}: JSON записи или её ключ. */
    static String spec(net.kyori.adventure.dialog.DialogLike dialog) {
        if (Proxy.isProxyClass(dialog.getClass())
                && Proxy.getInvocationHandler(dialog) instanceof Inline inline) {
            return inline.json();
        }
        if (dialog instanceof org.bukkit.Keyed keyed) {
            return keyed.getKey().toString();
        }
        throw new UnsupportedOperationException("unknown dialog " + dialog);
    }

    /** Значение или построитель: метод с аргументом пишет, без — читает. */
    private static <T> T make(Class<T> type, Class<?> built, Map<String, Object> fields) {
        InvocationHandler h = (proxy, method, args) -> {
            switch (method.getName()) {
                case "hashCode" -> {
                    return System.identityHashCode(proxy);
                }
                case "equals" -> {
                    return proxy == args[0];
                }
                case "toString" -> {
                    return type.getSimpleName() + fields;
                }
                case "build" -> {
                    return make(built, built, new HashMap<>(fields));
                }
                default -> { }
            }
            if (args == null || args.length == 0) {
                return fields.get(method.getName());
            }
            if (method.isDefault()) {
                return InvocationHandler.invokeDefault(proxy, method, args);
            }
            fields.put(method.getName(), args[0]);
            return proxy;
        };
        return type.cast(Proxy.newProxyInstance(Dialogs.class.getClassLoader(), new Class<?>[] {type}, h));
    }

    private static <T> T value(Class<T> type, Object... pairs) {
        Map<String, Object> m = new HashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            if (pairs[i + 1] != null) {
                m.put((String) pairs[i], pairs[i + 1]);
            }
        }
        return make(type, type, m);
    }

    private static <T> T builder(Class<T> type, Class<?> built, Object... pairs) {
        Map<String, Object> m = new HashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            m.put((String) pairs[i], pairs[i + 1]);
        }
        return make(type, built, m);
    }

    @Override
    public DialogBase.Builder dialogBaseBuilder(Component title) {
        return builder(DialogBase.Builder.class, DialogBase.class, "title", title,
                "canCloseWithEscape", true, "pause", true, "afterAction", DialogBase.DialogAfterAction.CLOSE,
                "body", List.of(), "inputs", List.of());
    }

    @Override
    public ActionButton.Builder actionButtonBuilder(Component label) {
        return builder(ActionButton.Builder.class, ActionButton.class, "label", label, "width", 150);
    }

    @Override
    public DialogAction.CustomClickAction register(DialogActionCallback callback, ClickCallback.Options options) {
        throw new UnsupportedOperationException("обратные вызовы диалогов Chunkwake пока не поддерживает");
    }

    @Override
    public DialogAction.StaticAction staticAction(ClickEvent value) {
        return value(DialogAction.StaticAction.class, "value", value);
    }

    @Override
    public DialogAction.CommandTemplateAction commandTemplate(String template) {
        return value(DialogAction.CommandTemplateAction.class, "template", template);
    }

    @Override
    public DialogAction.CustomClickAction customClick(Key id, BinaryTagHolder additions) {
        return value(DialogAction.CustomClickAction.class, "id", id, "additions", additions);
    }

    @Override
    public ItemDialogBody.Builder itemDialogBodyBuilder(ItemStack item) {
        return builder(ItemDialogBody.Builder.class, ItemDialogBody.class, "item", item,
                "showDecorations", true, "showTooltip", true, "width", 16, "height", 16);
    }

    @Override
    public PlainMessageDialogBody plainMessageDialogBody(Component contents) {
        return plainMessageDialogBody(contents, 200);
    }

    @Override
    public PlainMessageDialogBody plainMessageDialogBody(Component contents, int width) {
        return value(PlainMessageDialogBody.class, "contents", contents, "width", width);
    }

    @Override
    public BooleanDialogInput.Builder booleanBuilder(String key, Component label) {
        return builder(BooleanDialogInput.Builder.class, BooleanDialogInput.class, "key", key, "label", label,
                "initial", false, "onTrue", "true", "onFalse", "false");
    }

    @Override
    public NumberRangeDialogInput.Builder numberRangeBuilder(String key, Component label, float start, float end) {
        return builder(NumberRangeDialogInput.Builder.class, NumberRangeDialogInput.class, "key", key,
                "label", label, "start", start, "end", end, "width", 200, "labelFormat", "options.generic_value");
    }

    @Override
    public SingleOptionDialogInput.Builder singleOptionBuilder(String key, Component label,
            List<SingleOptionDialogInput.OptionEntry> entries) {
        return builder(SingleOptionDialogInput.Builder.class, SingleOptionDialogInput.class, "key", key,
                "label", label, "entries", entries, "width", 200, "labelVisible", true);
    }

    @Override
    public SingleOptionDialogInput.OptionEntry singleOptionEntry(String id, Component display, boolean initial) {
        return value(SingleOptionDialogInput.OptionEntry.class, "id", id, "display", display, "initial", initial);
    }

    @Override
    public TextDialogInput.Builder textBuilder(String key, Component label) {
        return builder(TextDialogInput.Builder.class, TextDialogInput.class, "key", key, "label", label,
                "width", 200, "labelVisible", true, "initial", "", "maxLength", 32);
    }

    @Override
    public TextDialogInput.MultilineOptions multilineOptions(Integer maxLines, Integer height) {
        return value(TextDialogInput.MultilineOptions.class, "maxLines", maxLines, "height", height);
    }

    @Override
    public ConfirmationType confirmation(ActionButton yes, ActionButton no) {
        return value(ConfirmationType.class, "yesButton", yes, "noButton", no);
    }

    @Override
    public DialogListType.Builder dialogList(RegistrySet<Dialog> dialogs) {
        return builder(DialogListType.Builder.class, DialogListType.class, "dialogs", dialogs,
                "columns", 2, "buttonWidth", 150);
    }

    @Override
    public MultiActionType.Builder multiAction(List<ActionButton> actions) {
        return builder(MultiActionType.Builder.class, MultiActionType.class, "actions", actions, "columns", 2);
    }

    @Override
    public NoticeType notice() {
        return notice(actionButtonBuilder(Component.translatable("gui.ok")).build());
    }

    @Override
    public NoticeType notice(ActionButton action) {
        return value(NoticeType.class, "action", action);
    }

    @Override
    public ServerLinksType serverLinks(ActionButton exitAction, int columns, int buttonWidth) {
        return value(ServerLinksType.class, "exitAction", exitAction, "columns", columns,
                "buttonWidth", buttonWidth);
    }

    // --- JSON (`Dialog.DIRECT_CODEC`) ---

    private static void put(JsonObject o, String name, Object v) {
        if (v == null) {
            return;
        }
        if (v instanceof Component c) {
            o.add(name, RegistryBuilders.component(c));
        } else if (v instanceof Boolean b) {
            o.addProperty(name, b);
        } else if (v instanceof Number n) {
            o.addProperty(name, n);
        } else {
            o.addProperty(name, v.toString());
        }
    }

    static JsonObject base(DialogBase b) {
        JsonObject o = new JsonObject();
        put(o, "title", b.title());
        put(o, "external_title", b.externalTitle());
        put(o, "can_close_with_escape", b.canCloseWithEscape());
        put(o, "pause", b.pause());
        o.addProperty("after_action", switch (b.afterAction()) {
            case CLOSE -> "close";
            case NONE -> "none";
            case WAIT_FOR_RESPONSE -> "wait_for_response";
        });
        JsonArray body = new JsonArray();
        b.body().forEach(e -> body.add(body(e)));
        o.add("body", body);
        JsonArray inputs = new JsonArray();
        b.inputs().forEach(e -> inputs.add(input(e)));
        o.add("inputs", inputs);
        return o;
    }

    private static JsonObject message(PlainMessageDialogBody m) {
        JsonObject o = new JsonObject();
        put(o, "contents", m.contents());
        put(o, "width", m.width());
        return o;
    }

    private static JsonObject body(DialogBody b) {
        if (b instanceof PlainMessageDialogBody m) {
            JsonObject o = message(m);
            o.addProperty("type", "minecraft:plain_message");
            return o;
        }
        ItemDialogBody i = (ItemDialogBody) b;
        JsonObject o = new JsonObject();
        o.addProperty("type", "minecraft:item");
        // Компоненты предмета в диалог пока не попадают.
        JsonObject item = new JsonObject();
        item.addProperty("id", i.item().getType().getKey().toString());
        item.addProperty("count", i.item().getAmount());
        o.add("item", item);
        if (i.description() != null) {
            o.add("description", message(i.description()));
        }
        put(o, "show_decorations", i.showDecorations());
        put(o, "show_tooltip", i.showTooltip());
        put(o, "width", i.width());
        put(o, "height", i.height());
        return o;
    }

    private static JsonObject input(DialogInput in) {
        JsonObject o = new JsonObject();
        put(o, "key", in.key());
        if (in instanceof BooleanDialogInput b) {
            o.addProperty("type", "minecraft:boolean");
            put(o, "label", b.label());
            put(o, "initial", b.initial());
            put(o, "on_true", b.onTrue());
            put(o, "on_false", b.onFalse());
        } else if (in instanceof NumberRangeDialogInput n) {
            o.addProperty("type", "minecraft:number_range");
            put(o, "label", n.label());
            put(o, "width", n.width());
            put(o, "label_format", n.labelFormat());
            put(o, "start", n.start());
            put(o, "end", n.end());
            put(o, "initial", n.initial());
            put(o, "step", n.step());
        } else if (in instanceof SingleOptionDialogInput s) {
            o.addProperty("type", "minecraft:single_option");
            put(o, "label", s.label());
            put(o, "width", s.width());
            put(o, "label_visible", s.labelVisible());
            JsonArray options = new JsonArray();
            for (var e : s.entries()) {
                JsonObject option = new JsonObject();
                put(option, "id", e.id());
                put(option, "display", e.display());
                put(option, "initial", e.initial());
                options.add(option);
            }
            o.add("options", options);
        } else {
            TextDialogInput t = (TextDialogInput) in;
            o.addProperty("type", "minecraft:text");
            put(o, "label", t.label());
            put(o, "width", t.width());
            put(o, "label_visible", t.labelVisible());
            put(o, "initial", t.initial());
            put(o, "max_length", t.maxLength());
            if (t.multiline() != null) {
                JsonObject m = new JsonObject();
                put(m, "max_lines", t.multiline().maxLines());
                put(m, "height", t.multiline().height());
                o.add("multiline", m);
            }
        }
        return o;
    }

    private static JsonObject button(ActionButton b) {
        JsonObject o = new JsonObject();
        put(o, "label", b.label());
        put(o, "tooltip", b.tooltip());
        put(o, "width", b.width());
        if (b.action() != null) {
            o.add("action", action(b.action()));
        }
        return o;
    }

    private static JsonElement action(DialogAction a) {
        JsonObject o = new JsonObject();
        if (a instanceof DialogAction.CommandTemplateAction c) {
            o.addProperty("type", "minecraft:dynamic/run_command");
            o.addProperty("template", c.template());
        } else if (a instanceof DialogAction.CustomClickAction c) {
            o.addProperty("type", "minecraft:dynamic/custom");
            o.addProperty("id", c.id().asString());
            if (c.additions() != null) {
                o.addProperty("additions", c.additions().string());
            }
        } else {
            // Статичное действие — то же, что `click_event` компонента.
            ClickEvent<?> click = ((DialogAction.StaticAction) a).value();
            JsonObject event = RegistryBuilders.component(Component.text("x").clickEvent(click))
                    .getAsJsonObject().getAsJsonObject("click_event");
            event.entrySet().forEach(e -> o.add(e.getKey().equals("action") ? "type" : e.getKey(), e.getValue()));
        }
        return o;
    }

    static JsonObject type(DialogType t) {
        JsonObject o = new JsonObject();
        if (t instanceof NoticeType n) {
            o.addProperty("type", "minecraft:notice");
            o.add("action", button(n.action()));
        } else if (t instanceof ConfirmationType c) {
            o.addProperty("type", "minecraft:confirmation");
            o.add("yes", button(c.yesButton()));
            o.add("no", button(c.noButton()));
        } else if (t instanceof MultiActionType m) {
            o.addProperty("type", "minecraft:multi_action");
            JsonArray actions = new JsonArray();
            m.actions().forEach(b -> actions.add(button(b)));
            o.add("actions", actions);
            if (m.exitAction() != null) {
                o.add("exit_action", button(m.exitAction()));
            }
            put(o, "columns", m.columns());
        } else if (t instanceof DialogListType l) {
            o.addProperty("type", "minecraft:dialog_list");
            if (!(l.dialogs() instanceof RegistryKeySet<?> keys)) {
                throw new UnsupportedOperationException("dialogList: только ссылки на записи реестра");
            }
            o.add("dialogs", RegistryBuilders.set(keys));
            if (l.exitAction() != null) {
                o.add("exit_action", button(l.exitAction()));
            }
            put(o, "columns", l.columns());
            put(o, "button_width", l.buttonWidth());
        } else {
            ServerLinksType s = (ServerLinksType) t;
            o.addProperty("type", "minecraft:server_links");
            if (s.exitAction() != null) {
                o.add("exit_action", button(s.exitAction()));
            }
            put(o, "columns", s.columns());
            put(o, "button_width", s.buttonWidth());
        }
        return o;
    }
}
