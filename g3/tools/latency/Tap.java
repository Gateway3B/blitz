// A tap injected like `adb shell input tap`, that also says when: the
// CLOCK_MONOTONIC time (System.nanoTime) just before the press and the release
// are handed to the input system, which is the clock SurfaceFlinger stamps
// frames with. `input tap` gives no time, and takes up to a second to start on
// older Android, so a tap's moment cannot be told from outside.
//
// Built by latency.mjs into a dex and run with app_process as the shell user
// (which may inject input), as scrcpy injects its events:
//   app_process -Djava.class.path=/data/local/tmp/g3-tap.dex / Tap X Y [HOLD_MS]
// Prints: down <ns> up <ns>

import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.MotionEvent;
import java.lang.reflect.Method;

public class Tap {
    public static void main(String[] args) throws Exception {
        float x = Float.parseFloat(args[0]);
        float y = Float.parseFloat(args[1]);
        long holdMs = args.length > 2 ? Long.parseLong(args[2]) : 60;

        // InputManagerGlobal from Android 14, InputManager before.
        Object manager;
        Method inject;
        try {
            Class<?> global = Class.forName("android.hardware.input.InputManagerGlobal");
            manager = global.getMethod("getInstance").invoke(null);
            inject = global.getMethod("injectInputEvent", InputEvent.class, int.class);
        } catch (ClassNotFoundException e) {
            Class<?> legacy = Class.forName("android.hardware.input.InputManager");
            manager = legacy.getMethod("getInstance").invoke(null);
            inject = legacy.getMethod("injectInputEvent", InputEvent.class, int.class);
        }
        long downTime = SystemClock.uptimeMillis();
        MotionEvent down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, x, y, 0);
        down.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        long downNs = System.nanoTime();
        // 0: INJECT_INPUT_EVENT_MODE_ASYNC, so the release is not held up by the app.
        inject.invoke(manager, down, 0);

        Thread.sleep(holdMs);

        long upTime = SystemClock.uptimeMillis();
        MotionEvent up = MotionEvent.obtain(downTime, upTime, MotionEvent.ACTION_UP, x, y, 0);
        up.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        long upNs = System.nanoTime();
        inject.invoke(manager, up, 0);

        System.out.println("down " + downNs + " up " + upNs);
    }
}
