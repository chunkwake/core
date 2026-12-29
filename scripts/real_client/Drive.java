// Агент внутри настоящего клиента: check.py шлёт в сокет строку команды и получает
// строку ответа — где игрок, кого он видит, что у них в руках. Окно скрыто.
import java.io.*; import java.net.*; import java.util.*; import java.util.concurrent.*;
import net.minecraft.client.Minecraft; import net.minecraft.client.KeyMapping;
import net.minecraft.world.entity.*; import net.minecraft.world.phys.*; import net.minecraft.world.InteractionHand;
import net.minecraft.core.*;
public class Drive {
  static volatile String jumps=""; static Vec3 last; static int nj;
  public static void premain(String a, java.lang.instrument.Instrumentation i){
    int port=Integer.parseInt(a);
    Thread t=new Thread(()->run(port),"drive"); t.setDaemon(true); t.start();
    Thread h=new Thread(()->{ try{ boolean hid=false; while(true){ Thread.sleep(hid?50:20); Minecraft mc; try{mc=Minecraft.getInstance();}catch(Throwable e){continue;} if(mc==null)continue;
      if(!hid&&mc.getWindow()!=null){ hid=true; Minecraft m=mc; mc.execute(()->{ org.lwjgl.sdl.SDLVideo.SDL_HideWindow(m.getWindow().handle()); m.options.pauseOnLostFocus=false; }); }
      Minecraft m=mc; mc.execute(()->{ var p=m.player; if(p==null){last=null;return;} Vec3 n=p.position(); if(last!=null&&n.distanceTo(last)>1.5){nj++; jumps+=String.format(Locale.ROOT,"%.1f,%.1f,%.1f>%.1f,%.1f,%.1f;",last.x,last.y,last.z,n.x,n.y,n.z);} last=n; }); } }catch(InterruptedException e){} },"watch"); h.setDaemon(true); h.start();
  }
  static void run(int port){ try(ServerSocket s=new ServerSocket(port,5,InetAddress.getLoopbackAddress())){ while(true){ Socket c=s.accept(); var r=new BufferedReader(new InputStreamReader(c.getInputStream(),"UTF-8")); var w=new PrintWriter(new OutputStreamWriter(c.getOutputStream(),"UTF-8"),true); String l; while((l=r.readLine())!=null){ String q=l; String out; try{ Minecraft mc=Minecraft.getInstance(); if(mc==null){out="null";} else out=mc.submit(()->{ try{return go(mc,q);}catch(Throwable e){StringWriter x=new StringWriter(); e.printStackTrace(new PrintWriter(x)); return "ERR "+x.toString().replace('\n',' ');} }).get(20,TimeUnit.SECONDS);}catch(Throwable e){out="ERR "+e;} w.println(out==null?"":out.replace('\n',' ')); } } }catch(Exception e){e.printStackTrace();} }
  static String f(double... v){ StringBuilder b=new StringBuilder(); for(double d:v)b.append(b.length()>0?",":"").append(String.format(Locale.ROOT,"%.3f",d)); return b.toString(); }
  static String type(Entity e){ return BuiltIn(e); }
  static String BuiltIn(Entity e){ return net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE.getKey(e.getType()).getPath(); }
  static String desc(Entity e){ var b=e.getBoundingBox(); String s="id="+e.getId()+" type="+type(e)+" name="+e.getPlainTextName().replace(' ','_')+" pos="+f(e.getX(),e.getY(),e.getZ())+" base="+f(e.getPositionCodec().getBase().x,e.getPositionCodec().getBase().y,e.getPositionCodec().getBase().z)+" rot="+f(e.getYRot(),e.getXRot())+" ground="+e.onGround()+" pose="+e.getPose()+" box="+f(b.minX,b.minY,b.minZ,b.maxX,b.maxY,b.maxZ)+" vehicle="+(e.getVehicle()==null?"-":type(e.getVehicle())+"#"+e.getVehicle().getId())+" water="+e.isInWater()+" swim="+e.isSwimming()+" sprint="+e.isSprinting();
    if(e instanceof LivingEntity l){ s+=" main="+l.getMainHandItem().getItem()+" off="+l.getOffhandItem().getItem()+" head="+l.getItemBySlot(EquipmentSlot.HEAD).getItem()+" using="+l.isUsingItem()+" hp="+l.getHealth()+" fall="+l.isFallFlying(); } return s; }
  static KeyMapping key(Minecraft mc,String n){ var o=mc.options; return switch(n){case "up"->o.keyUp;case "down"->o.keyDown;case "jump"->o.keyJump;case "shift"->o.keyShift;case "sprint"->o.keySprint;case "use"->o.keyUse;case "attack"->o.keyAttack;default->throw new IllegalArgumentException(n);}; }
  // Маршрут для walk.py: «тиков клавиши поворот наклон;…». Ввод игра читает ровно раз за
  // тик, здесь же пишется, где игрок был перед этим тиком.
  static class Route extends net.minecraft.client.player.ClientInput {
    final net.minecraft.client.player.LocalPlayer p; final net.minecraft.client.player.ClientInput before; final String[] legs; int leg, left; final StringBuilder rows=new StringBuilder(); boolean done;
    Route(net.minecraft.client.player.LocalPlayer p,String script){ this.p=p; before=p.input; legs=script.split(";"); left=Integer.parseInt(legs[0].split(" ")[0]); }
    @Override public void tick(){
      Vec3 v=p.getDeltaMovement(); rows.append(p.getX()+" "+p.getY()+" "+p.getZ()+" "+v.x+" "+v.y+" "+v.z+" "+(p.onGround()?1:0)+(p.horizontalCollision?1:0)+(p.isSprinting()?1:0)+(p.isSwimming()?1:0)+(p.isCrouching()?1:0)+(p.getAbilities().flying?1:0)+" "+p.getPose()+"|");
      while(left==0){ if(++leg>=legs.length){ done=true; keyPresses=net.minecraft.world.entity.player.Input.EMPTY; moveVector=Vec2.ZERO; p.input=before; return; } left=Integer.parseInt(legs[leg].split(" ")[0]); }
      left--; String[] q=legs[leg].split(" "); var k=Arrays.asList(q[1].split(",")); p.setYRot(Float.parseFloat(q[2])); p.setXRot(Float.parseFloat(q[3]));
      keyPresses=new net.minecraft.world.entity.player.Input(k.contains("up"),k.contains("down"),k.contains("left"),k.contains("right"),k.contains("jump"),k.contains("shift"),k.contains("sprint"));
      moveVector=new Vec2(side(k,"left","right"),side(k,"up","down")).normalized();
    }
    static float side(List<String> k,String a,String b){ return k.contains(a)==k.contains(b)?0:k.contains(a)?1:-1; }
  }
  static Route route;
  static String go(Minecraft mc,String l){ String[] a=l.split(" ",2); String r=a.length>1?a[1]:""; var p=mc.player;
    if(a[0].equals("ready")) return p!=null&&mc.gui.screen()==null&&mc.level!=null?"yes":"no "+(mc.gui.screen()==null?"":mc.gui.screen().getClass().getSimpleName()+" "+mc.gui.screen().getTitle().getString());
    if(a[0].equals("quit")){ mc.stop(); return "bye"; }
    if(p==null) return "ERR no player";
    switch(a[0]){
      case "me": return desc(p)+" dim="+mc.level.dimension().identifier()+" flying="+p.getAbilities().flying+" food="+p.getFoodData().getFoodLevel()+" jumps="+nj;
      case "jumps": { String s=nj+" "+jumps; nj=0; jumps=""; return s; }
      case "cmd": p.connection.sendCommand(r); return "ok";
      case "chat": p.connection.sendChat(r); return "ok";
      case "keys": { for(String k:List.of("up","down","jump","shift","sprint","use","attack")) key(mc,k).setDown(Arrays.asList(r.split(",")).contains(k)); return "ok"; }
      case "look": { String[] v=r.split(" "); p.setYRot(Float.parseFloat(v[0])); p.setXRot(Float.parseFloat(v[1])); return "ok"; }
      case "slot": p.getInventory().setSelectedSlot(Integer.parseInt(r)); return "ok";
      case "list": { StringBuilder b=new StringBuilder(); for(Entity e:mc.level.entitiesForRendering()) if(e!=p&&(r.isEmpty()||type(e).equals(r))) b.append(desc(e)).append(" | "); return b.toString(); }
      case "interact": { for(Entity e:mc.level.entitiesForRendering()) if(type(e).equals(r)){ var res=mc.gameMode.interact(p,e,new EntityHitResult(e,e.position()),InteractionHand.MAIN_HAND); return "ok "+res; } return "none"; }
      case "attack": { for(Entity e:mc.level.entitiesForRendering()) if(e!=p&&type(e).equals(r)){ mc.gameMode.attack(p,e); return "ok"; } return "none"; }
      case "pick": { try { var f=Minecraft.class.getDeclaredMethod("pickBlockOrEntity"); f.setAccessible(true); f.invoke(mc); } catch(ReflectiveOperationException e){ return "fail "+e; } return "ok "+mc.hitResult.getType(); }
      case "use": return "ok "+mc.gameMode.useItem(p,InteractionHand.MAIN_HAND);
      case "cooldown": return ""+p.getCooldowns().getCooldownPercent(p.getMainHandItem(),0f);
      case "f3": mc.debugEntries.setOverlayVisible(r.equals("on")); return "ok "+mc.debugEntries.isOverlayVisible()+" brand="+p.connection.serverBrand();
      case "block": { String[] v=r.split(" "); var pos=new BlockPos(Integer.parseInt(v[0]),Integer.parseInt(v[1]),Integer.parseInt(v[2])); return ""+mc.level.getBlockState(pos)+" fluid="+mc.level.getFluidState(pos)+" hasFluid="+mc.level.getChunkAt(pos).getSection(mc.level.getChunkAt(pos).getSectionIndex(pos.getY())).hasFluid(); }
      case "walk": route=new Route(p,r); p.input=route; return "ok";
      case "walked": return route.done?route.rows.toString():"";
      case "cells": { String[] v=r.split(" "); int[] c=new int[6]; for(int i=0;i<6;i++) c[i]=Integer.parseInt(v[i]); StringBuilder b=new StringBuilder(); String was=null; int n=0; for(int y=c[1];y<=c[4];y++) for(int z=c[2];z<=c[5];z++) for(int x=c[0];x<=c[3];x++){ String s=net.minecraft.commands.arguments.blocks.BlockStateParser.serialize(mc.level.getBlockState(new BlockPos(x,y,z))); if(s.equals(was)) n++; else { if(was!=null) b.append(n+" "+was+"|"); was=s; n=1; } } return b+""+n+" "+was; }
      case "attributes": { StringBuilder b=new StringBuilder(); for(var i:p.getAttributes().getSyncableAttributes()) b.append(i.getAttribute().getRegisteredName()+" "+i.getValue()+"|"); for(var e:p.getActiveEffects()) b.append("effect "+e.getEffect().getRegisteredName()+" "+e.getAmplifier()+"|"); return b.toString(); }
      case "tab": { StringBuilder b=new StringBuilder(); for(var i:p.connection.getOnlinePlayers()) b.append(i.getProfile().name()).append(' '); return b.toString(); }
    } return "ERR ?"; }
}
