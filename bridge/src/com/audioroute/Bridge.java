package com.audioroute;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

public final class Bridge {

    static final String SHELL_PKG = "com.android.shell";
    static final int ROLE_OUTPUT = 0, ROLE_INPUT = 1;
    static final int DEVICE_ROLE_PREFERRED = 1, DEVICE_ROLE_DISABLED = 2;
    static final int[] PRESETS = {1, 5, 6, 7, 9, 10}; // MIC, CAMCORDER, VOICE_RECOGNITION, VOICE_COMMUNICATION, UNPROCESSED, VOICE_PERFORMANCE
    static final String[] PRESET_NAMES = {"MIC", "CAMCORDER", "VOICE_RECOGNITION", "VOICE_COMMUNICATION", "UNPROCESSED", "VOICE_PERFORMANCE"};

    static Object svc;
    static Class<?> asCls, adaCls, apsCls, ibinderCls;
    static final List<String> steps = new ArrayList<String>();
    static final StringBuilder devicesJson = new StringBuilder();
    static final StringBuilder dataJson = new StringBuilder();

    public static void main(String[] args) {
        boolean ok = true;
        String error = null;
        try {
            init();
            if (args.length == 0) throw new IllegalArgumentException("no command");
            String cmd = args[0];
            if (cmd.equals("devices")) cmdDevices();
            else if (cmd.equals("presets")) cmdPresets();
            else if (cmd.equals("input")) cmdInput(args);
            else if (cmd.equals("input-reset")) cmdInputReset(args);
            else if (cmd.equals("output")) cmdOutput(args);
            else if (cmd.equals("output-reset")) cmdOutputReset(args);
            else if (cmd.equals("force")) cmdForce(args);
            else if (cmd.equals("getforces")) cmdGetForces();
            else throw new IllegalArgumentException("unknown command: " + cmd);
        } catch (Throwable t) {
            ok = false;
            error = t.getClass().getSimpleName() + ": " + t.getMessage();
        }
        StringBuilder j = new StringBuilder();
        j.append("{\"ok\":").append(ok);
        if (error != null) j.append(",\"error\":\"").append(esc(error)).append('"');
        j.append(",\"steps\":[");
        for (int i = 0; i < steps.size(); i++) {
            if (i > 0) j.append(',');
            j.append('"').append(esc(steps.get(i))).append('"');
        }
        j.append("],\"devices\":[").append(devicesJson).append("],\"data\":{").append(dataJson).append("}}");
        System.out.println(j);
        System.exit(ok ? 0 : 1);
    }

    static void init() throws Exception {
        ibinderCls = Class.forName("android.os.IBinder");
        Object binder = Class.forName("android.os.ServiceManager")
                .getMethod("getService", String.class).invoke(null, "audio");
        if (binder == null) throw new IllegalStateException("audio service unavailable");
        svc = Class.forName("android.media.IAudioService$Stub")
                .getMethod("asInterface", ibinderCls).invoke(null, binder);
        asCls = Class.forName("android.media.AudioSystem");
        try { adaCls = Class.forName("android.media.AudioDeviceAttributes"); } catch (Throwable t) { adaCls = null; }
        try { apsCls = Class.forName("android.media.audiopolicy.AudioProductStrategy"); } catch (Throwable t) { apsCls = null; }
    }

    // ---------- generic signature-adaptive invocation (InternalMicGuard-style) ----------

    static final class Res {
        boolean ok; Object val; String sig;
        Res(boolean ok, Object val, String sig) { this.ok = ok; this.val = val; this.sig = sig; }
    }

    static String sig(Method m) {
        StringBuilder b = new StringBuilder(m.getName()).append('(');
        Class<?>[] ps = m.getParameterTypes();
        for (int i = 0; i < ps.length; i++) { if (i > 0) b.append(','); b.append(ps[i].getSimpleName()); }
        return b.append(')').toString();
    }

    static Object[] buildArgs(Method m, int[] ints, List<Object> devs, Object single, Object strat) {
        Class<?>[] ps = m.getParameterTypes();
        Object[] args = new Object[ps.length];
        int next = 0;
        for (int i = 0; i < ps.length; i++) {
            Class<?> p = ps[i];
            if (p == int.class) {
                if (next >= ints.length) return null;
                args[i] = ints[next++];
            } else if (List.class.isAssignableFrom(p)) {
                if (devs == null) return null;
                args[i] = devs;
            } else if (p == String.class) {
                args[i] = SHELL_PKG;
            } else if (adaCls != null && p == adaCls) {
                if (single == null) return null;
                args[i] = single;
            } else if (apsCls != null && p == apsCls) {
                if (strat == null) return null;
                args[i] = strat;
            } else {
                return null;
            }
        }
        return next == ints.length ? args : null;
    }

    static Res call(Class<?> cls, Object inst, String name, int[] ints, List<Object> devs, Object single, Object strat) {
        Res last = null;
        for (Method m : cls.getMethods()) {
            if (!m.getName().equals(name)) continue;
            Object[] args = buildArgs(m, ints, devs, single, strat);
            if (args == null) continue;
            try {
                return new Res(true, m.invoke(inst, args), sig(m));
            } catch (InvocationTargetException e) {
                last = new Res(false, e.getCause() != null ? e.getCause() : e, sig(m));
            } catch (Throwable t) {
                last = new Res(false, t, sig(m));
            }
        }
        return last;
    }

    /** Try IAudioService first (Android 12-14), then AudioSystem statics (15+). */
    static boolean tryRouting(String name, int[] ints, List<Object> devs, Object single, Object strat, String tag) {
        Res r = call(svc.getClass(), svc, name, ints, devs, single, strat);
        if (r == null || !r.ok) {
            Res r2 = call(asCls, null, name, ints, devs, single, strat);
            if (r2 != null && r2.ok) r = r2;
            else if (r == null) r = r2;
        }
        if (r == null) { step(tag + " " + name + ": unavailable"); return false; }
        if (!r.ok) { step(tag + " " + name + ": ERR " + r.val); return false; }
        step(tag + " " + name + ": " + fmt(r.val));
        return true;
    }

    static String fmt(Object v) {
        if (v == null) return "ok";
        if (v instanceof Integer) return ((Integer) v) == 0 ? "SUCCESS(0)" : ("status=" + v);
        if (v instanceof List) return ((List<?>) v).size() + " device(s)";
        return String.valueOf(v);
    }

    static void step(String s) { steps.add(s); }

    static Object ada(int role, int type, String addr) throws Exception {
        if (adaCls == null) throw new IllegalStateException("AudioDeviceAttributes unavailable on this Android");
        try {
            return adaCls.getConstructor(int.class, int.class, String.class).newInstance(role, type, addr);
        } catch (NoSuchMethodException e) {
            return adaCls.getConstructor(int.class, String.class).newInstance(type, addr);
        }
    }

    static List<Object> one(Object o) { List<Object> l = new ArrayList<Object>(); l.add(o); return l; }

    static List<Object> parseCsv(int role, String csv) throws Exception {
        List<Object> out = new ArrayList<Object>();
        if (csv == null || csv.equals("-") || csv.isEmpty()) return out;
        String[] parts = csv.split(",");
        for (String p : parts) {
            int bar = p.indexOf('|');
            if (bar <= 0) continue;
            int type = Integer.parseInt(p.substring(0, bar));
            String addr = p.substring(bar + 1);
            out.add(ada(role, type, addr));
        }
        return out;
    }

    // ---------- commands ----------

    static void cmdInput(String[] a) throws Exception {
        int type = Integer.parseInt(a[1]);
        String addr = a[2];
        List<Object> blocks = parseCsv(ROLE_INPUT, a.length > 3 ? a[3] : "-");
        Object mic = type > 0 ? ada(ROLE_INPUT, type, addr) : null;
        for (int i = 0; i < PRESETS.length; i++) {
            int p = PRESETS[i];
            String tag = PRESET_NAMES[i] + "(" + p + ")";
            tryRouting("clearPreferredDevicesForCapturePreset", new int[]{p}, null, null, null, tag);
            if (mic != null)
                tryRouting("setPreferredDevicesForCapturePreset", new int[]{p}, one(mic), null, null, tag);
            if (!blocks.isEmpty()) {
                boolean b = tryRouting("setDevicesRoleForCapturePreset", new int[]{p, DEVICE_ROLE_DISABLED}, blocks, null, null, tag);
                if (!b) tryRouting("addDevicesRoleForCapturePreset", new int[]{p, DEVICE_ROLE_DISABLED}, blocks, null, null, tag);
            }
            tryRouting("getPreferredDevicesForCapturePreset", new int[]{p}, null, null, null, tag);
        }
    }

    static void cmdInputReset(String[] a) throws Exception {
        List<Object> blocks = parseCsv(ROLE_INPUT, a.length > 1 ? a[1] : "-");
        for (int i = 0; i < PRESETS.length; i++) {
            int p = PRESETS[i];
            String tag = PRESET_NAMES[i] + "(" + p + ")";
            tryRouting("clearPreferredDevicesForCapturePreset", new int[]{p}, null, null, null, tag);
            boolean c = tryRouting("clearDevicesRoleForCapturePreset", new int[]{p, DEVICE_ROLE_DISABLED}, null, null, null, tag);
            if (!c && !blocks.isEmpty())
                tryRouting("removeDevicesRoleForCapturePreset", new int[]{p, DEVICE_ROLE_DISABLED}, blocks, null, null, tag);
        }
    }

    static final class Strategy {
        int id; String name; Object obj;
        Strategy(int id, String name, Object obj) { this.id = id; this.name = name; this.obj = obj; }
    }

    static List<Strategy> strategies() {
        List<Strategy> out = new ArrayList<Strategy>();
        Object list = null;
        Res r = call(svc.getClass(), svc, "getAudioProductStrategies", new int[0], null, null, null);
        if (r != null && r.ok && r.val instanceof List) list = r.val;
        if (list == null && apsCls != null) {
            try { list = apsCls.getMethod("getAudioProductStrategies").invoke(null); } catch (Throwable t) { /* ignore */ }
        }
        if (list instanceof List) {
            for (Object o : (List<?>) list) {
                try {
                    int id = (Integer) o.getClass().getMethod("getId").invoke(o);
                    String name = String.valueOf(o.getClass().getMethod("getName").invoke(o));
                    out.add(new Strategy(id, name, o));
                } catch (Throwable t) { /* skip malformed entry */ }
            }
        }
        return out;
    }

    static boolean selected(String name, boolean includeCalls) {
        String n = name.toUpperCase();
        if (n.contains("MEDIA") || n.contains("SONIFICATION") || n.contains("ACCESSIBILITY")
                || n.contains("REROUTING") || n.contains("DTMF")) return true;
        return includeCalls && n.contains("PHONE");
    }

    static void cmdOutput(String[] a) throws Exception {
        int type = Integer.parseInt(a[1]);
        String addr = a[2];
        boolean calls = a[3].equals("1");
        List<Object> blocks = parseCsv(ROLE_OUTPUT, a[4]);
        int fallback = Integer.parseInt(a[5]);
        Object dev = type > 0 ? ada(ROLE_OUTPUT, type, addr) : null;

        List<Strategy> strats = strategies();
        boolean anySet = false, anyBlock = false;
        for (Strategy s : strats) {
            if (!selected(s.name, calls)) continue;
            String tag = s.name + "[" + s.id + "]";
            if (dev != null) {
                tryRouting("removePreferredDevicesForStrategy", new int[]{s.id}, null, null, null, tag);
                boolean d = tryRouting("setPreferredDevicesForStrategy", new int[]{s.id}, one(dev), null, null, tag);
                if (!d) d = tryRouting("setDevicesRoleForStrategy", new int[]{s.id, DEVICE_ROLE_PREFERRED}, one(dev), null, null, tag);
                if (!d && s.obj != null) d = tryRouting("setPreferredDeviceForStrategy", new int[0], null, dev, s.obj, tag);
                anySet |= d;
            }
            if (!blocks.isEmpty()) {
                boolean b = tryRouting("setDevicesRoleForStrategy", new int[]{s.id, DEVICE_ROLE_DISABLED}, blocks, null, null, tag);
                if (!b) {
                    for (Object blk : blocks)
                        b |= tryRouting("setDeviceAsNonDefaultForStrategy", new int[]{s.id}, null, blk, null, tag);
                }
                anyBlock |= b;
            }
        }
        if (strats.isEmpty() || ((dev != null && !anySet) || (!blocks.isEmpty() && !anyBlock))) {
            // Legacy fallback: AudioSystem.setForceUse (works Android 9+)
            int cfg = dev != null ? fallback : (!blocks.isEmpty() ? 1 : 0);
            asCls.getMethod("setForceUse", int.class, int.class).invoke(null, 1, cfg); // FOR_MEDIA
            step("fallback setForceUse(FOR_MEDIA," + cfg + ")");
            if (calls) {
                int ccfg = cfg == 1 ? 1 : 0;
                asCls.getMethod("setForceUse", int.class, int.class).invoke(null, 0, ccfg); // FOR_COMMUNICATION
                step("fallback setForceUse(FOR_COMMUNICATION," + ccfg + ")");
            }
        }
    }

    static void cmdOutputReset(String[] a) throws Exception {
        List<Object> blocks = parseCsv(ROLE_OUTPUT, a.length > 1 ? a[1] : "-");
        for (Strategy s : strategies()) {
            String tag = s.name + "[" + s.id + "]";
            tryRouting("removePreferredDevicesForStrategy", new int[]{s.id}, null, null, null, tag);
            tryRouting("clearDevicesRoleForStrategy", new int[]{s.id, DEVICE_ROLE_PREFERRED}, null, null, null, tag);
            tryRouting("clearDevicesRoleForStrategy", new int[]{s.id, DEVICE_ROLE_DISABLED}, null, null, null, tag);
            if (s.obj != null) tryRouting("removePreferredDeviceForStrategy", new int[0], null, null, s.obj, tag);
            for (Object blk : blocks)
                tryRouting("removeDeviceAsNonDefaultForStrategy", new int[]{s.id}, null, blk, null, tag);
        }
        asCls.getMethod("setForceUse", int.class, int.class).invoke(null, 1, 0);
        asCls.getMethod("setForceUse", int.class, int.class).invoke(null, 0, 0);
        step("force-use media/communication reset to NONE");
    }

    static void cmdForce(String[] a) throws Exception {
        int usage = Integer.parseInt(a[1]);
        int cfg = Integer.parseInt(a[2]);
        Object r = asCls.getMethod("setForceUse", int.class, int.class).invoke(null, usage, cfg);
        step("setForceUse(" + usage + "," + cfg + "): " + fmt(r));
    }

    static void cmdGetForces() throws Exception {
        Method g = asCls.getMethod("getForceUse", int.class);
        for (int u = 0; u <= 4; u++) {
            if (dataJson.length() > 0) dataJson.append(',');
            dataJson.append('"').append(u).append("\":").append(g.invoke(null, u));
        }
    }

    static void cmdDevices() throws Exception {
        Method m = null;
        try { m = asCls.getMethod("getDevices", int.class); } catch (NoSuchMethodException e) { /* old API */ }
        if (m == null) { step("AudioSystem.getDevices(int) unavailable; use dumpsys-based status"); return; }
        for (int role = 0; role <= 1; role++) {
            Object arr = m.invoke(null, role);
            if (!(arr instanceof Object[])) continue;
            for (Object o : (Object[]) arr) {
                int type = (Integer) o.getClass().getMethod("getType").invoke(o);
                String addr = String.valueOf(o.getClass().getMethod("getAddress").invoke(o));
                if (devicesJson.length() > 0) devicesJson.append(',');
                devicesJson.append("{\"role\":").append(role)
                        .append(",\"type\":").append(type)
                        .append(",\"address\":\"").append(esc(addr)).append("\"}");
            }
        }
    }

    static void cmdPresets() throws Exception {
        for (int i = 0; i < PRESETS.length; i++) {
            if (dataJson.length() > 0) dataJson.append(',');
            dataJson.append('"').append(PRESETS[i]).append("\":[");
            Res r = call(svc.getClass(), svc, "getPreferredDevicesForCapturePreset", new int[]{PRESETS[i]}, null, null, null);
            if (r != null && r.ok && r.val instanceof List) {
                boolean first = true;
                for (Object o : (List<?>) r.val) {
                    if (!first) dataJson.append(',');
                    first = false;
                    int type = (Integer) o.getClass().getMethod("getType").invoke(o);
                    String addr = String.valueOf(o.getClass().getMethod("getAddress").invoke(o));
                    dataJson.append("{\"type\":").append(type).append(",\"address\":\"").append(esc(addr)).append("\"}");
                }
            }
            dataJson.append(']');
        }
    }

    static String esc(String s) {
        if (s == null) return "";
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"': b.append("\\\""); break;
                case '\\': b.append("\\\\"); break;
                case '\n': b.append("\\n"); break;
                case '\r': b.append("\\r"); break;
                case '\t': b.append("\\t"); break;
                default:
                    if (c < 0x20) b.append(String.format("\\u%04x", (int) c));
                    else b.append(c);
            }
        }
        return b.toString();
    }
}
