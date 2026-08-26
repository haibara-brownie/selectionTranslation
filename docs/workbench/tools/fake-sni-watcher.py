#!/usr/bin/env python3
"""一个最小的 StatusNotifierWatcher，专门用来复现「应用比面板先起来」的竞态。

为什么需要它：托盘注册失败只在**开机**那一刻发生（XDG autostart 和桌面面板并行
拉起，谁先谁后没保证），而登录之后面板一直在，怎么重启应用都复现不出来。
拿它配 `dbus-run-session` 可以在一个干净的会话总线上把时序倒过来：

    dbus-run-session -- bash -c '
        ./target/release/seltrans-tauri tray &   # 先起应用，此时没有 watcher
        sleep 4
        python3 docs/workbench/tools/fake-sni-watcher.py &   # 面板姗姗来迟
        sleep 4
    '

预期：应用在没有 watcher 时不报硬错误（日志里是「托盘还没挂上，等面板出现」），
watcher 一出现就自动补注册，本脚本打印出收到的 item 名，应用日志里出现
「托盘已挂上面板」。这两条日志成对出现才算这条路是通的。

只实现 ksni 真正会用到的那几样，不是一个能用的托盘。
"""

import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

BUS_NAME = "org.kde.StatusNotifierWatcher"
OBJ_PATH = "/StatusNotifierWatcher"


class Watcher(dbus.service.Object):
    def __init__(self, bus_name):
        # 必须把 BusName 传进来并**保住引用**：dbus-python 里 BusName 一旦被 GC
        # 就会把名字释放掉。写成 `dbus.service.BusName(...)` 不赋值，名字claim完
        # 立刻就没了 —— 表现是对端刚看到名字出现就又收到 ServiceUnknown。踩过。
        super().__init__(bus_name, OBJ_PATH)
        self.bus_name = bus_name
        self.items = []

    @dbus.service.method(BUS_NAME, in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        # ksni 传的是自己的总线名（:1.x）；路径固定 /StatusNotifierItem
        name = service if not service.startswith("/") else sender + service
        self.items.append(name)
        print(f"[watcher] 收到注册：{name}", flush=True)
        self.StatusNotifierItemRegistered(name)

    @dbus.service.method(BUS_NAME, in_signature="s")
    def RegisterStatusNotifierHost(self, service):
        print(f"[watcher] 收到 host 注册：{service}", flush=True)

    @dbus.service.signal(BUS_NAME, signature="s")
    def StatusNotifierItemRegistered(self, service):
        pass

    # ── 属性 ──────────────────────────────────────────────────────────────
    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        return self.GetAll(iface).get(prop, "")

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        if iface != BUS_NAME:
            return {}
        return {
            "RegisteredStatusNotifierItems": dbus.Array(self.items, signature="s"),
            "IsStatusNotifierHostRegistered": dbus.Boolean(True),
            "ProtocolVersion": dbus.Int32(0),
        }


def main():
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    if bus.name_has_owner(BUS_NAME):
        sys.exit(f"{BUS_NAME} 已经有人占着了——别在真实会话里跑这个脚本")
    watcher = Watcher(dbus.service.BusName(BUS_NAME, bus))
    print(f"[watcher] 已占用 {BUS_NAME}，等注册……", flush=True)
    GLib.MainLoop().run()
    del watcher


if __name__ == "__main__":
    main()
