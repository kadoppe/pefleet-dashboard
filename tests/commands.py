"""Exercise the installed command using only temporary executables and PTYs."""
import contextlib
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest

binary = Path(sys.argv.pop()).resolve()
fixture = json.loads(Path(__file__).with_name("texts").joinpath("top-small.json").read_text())
override = "PEFLEET_DASHBOARD_CORE"

STUB = r"""
import json, os, sys, time
from pathlib import Path
Path("called").write_text(json.dumps(sys.argv[1:]))
Path("pid").write_text(str(os.getpid()))
assert not sys.stdin.read()
if "warn" in os.environ:
    sys.stderr.write("PRIVATE"*30000)
if "die" in os.environ:
    os.kill(os.getpid(), 15)
if "stall" in os.environ:
    time.sleep(20)
if "--stream" not in sys.argv or "exit" in os.environ:
    sys.stdout.buffer.write(Path("snapshot").read_bytes())
    sys.exit(int(os.getenv("exit",0)))
i = 0
while True:
    p = Path("frame"+str(i))
    if p.exists():
        data = p.read_bytes()
        os.write(1,data[:7])
        time.sleep(.03)
        os.write(1,data[7:])
        i += 1
    else:
        time.sleep(.02)
"""

def script(path, body):
    path.write_text("#!" + sys.executable + "\n" + body)
    path.chmod(0o700)

def state(name="shop"):
    v = json.loads(json.dumps(fixture))
    v.update(as_of=int(time.time()), span=604800)
    v["queue"].update(name=name, home="/"+name)
    for g in v["goals"]:
        g["diff"] = ["git", "-C", "/tmp/test dir", "diff", "main...topic"]
        g["doing"] = {"tool":"test","text":"PRIVATE"}
        g["from"] = "PRIVATE"
    v["wire"] = [{"text":"PRIVATE","event":"tool","at":v["as_of"],"goal":"tax-rules"}]
    return v

class Commands(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name).resolve()
        tools = self.d.parent / (self.d.name+" tools")
        tools.mkdir()
        self.addCleanup(shutil.rmtree, tools)
        self.exe = tools/"pefleet-dashboard"
        shutil.copy(binary, self.exe)
        self.core = tools/"pefleet"
        script(self.core, STUB)
        for tool in ("pefleet","git"):
            script(self.d/tool, 'open("decoy","w").close()')
        self.env = dict(HOME=str(self.d), XDG_STATE_HOME=str(self.d), TERM="xterm",
                        PATH=f".::{self.d}:{tools}:/usr/bin:/bin", LANG="C", NO_COLOR="1")
        self.snapshot(state())

    def tearDown(self):
        self.assertFalse((self.d/"decoy").exists())

    def snapshot(self, obj):
        (self.d/"snapshot").write_text(json.dumps(obj))

    def call(self,*args,code=0):
        result = subprocess.run([self.exe,*args],cwd=self.d,env=self.env,
                                capture_output=True,timeout=5)
        self.assertEqual(result.returncode,code,result.stderr[:200])
        self.assertNotIn(b"PRIVATE",result.stderr+result.stdout)
        return result

    def argv(self):
        return json.loads((self.d/"called").read_text())

    def test_html(self):
        v = state("<script>&")
        v["goals"][0]["needs_person"]={"why":"park","text":"PRIVATE"}
        self.snapshot(v)
        self.env["warn"]="1"
        page=self.call("html").stdout
        self.assertEqual(self.argv(),["state"])
        for text in [b"&lt;script&gt;&amp;",b"Needs you",b"Running",b"Waiting and pending",
                     b"default-src 'none'",b"pefleet-dashboard html"]:
            self.assertIn(text,page)
        for text in [b"<script",b"href=",b"src=",b"main...topic",b"test dir"]:
            self.assertNotIn(text,page)
        v.update(goals=[],daemon=None)
        self.snapshot(v)
        self.assertIn(b"No goals",self.call("html").stdout)
        v["queue"]["problem"]="PRIVATE"
        self.snapshot(v)
        for code in (0,1):
            self.env["exit"]=str(code)
            self.assertIn(b"Queue unavailable",self.call("html",code=code).stdout)

    def test_discovery(self):
        alt=self.core.with_name("other cli")
        self.core.rename(alt)
        self.assertIn(override.encode(),self.call("html",code=1).stderr)
        for bad in ["", "./pefleet",str(self.exe),str(self.d)]:
            self.env[override]=bad
            self.call("html",code=1)
        self.env[override]=str(alt)
        self.call("html")
        self.snapshot({"invalid":"PRIVATE"})
        self.assertFalse(self.call("html",code=1).stdout)
        self.env["exit"]="37"
        self.call("html",code=37)
        self.env["die"]="yes"
        self.call("html",code=143)

    def test_usage(self):
        self.core.unlink()
        self.call("--version")
        self.call("--help")
        self.call("top","--all","--from","x",code=1)
        self.call("top","--from",code=1)
        self.call("html","--work",code=2)
        self.call("top",code=1)
        self.assertFalse((self.d/"called").exists())

    def frame(self,i,*records):
        temp=self.d/"writing"
        temp.write_text("".join(json.dumps(r)+"\n" for r in records))
        temp.rename(self.d/("frame"+str(i)))

    def resize(self,w,h):
        fcntl.ioctl(self.slave,termios.TIOCSWINSZ,struct.pack("HHHH",h,w,0,0))

    @contextlib.contextmanager
    def terminal(self,*args):
        self.master,self.slave=pty.openpty()
        self.resize(100,32)
        before=termios.tcgetattr(self.slave)
        self.output=b""
        p=subprocess.Popen([self.exe,"top","--ascii","--still",*args],
                           cwd=self.d,env=self.env,stdin=self.slave,stdout=self.slave,
                           stderr=subprocess.PIPE)
        try:
            yield p
            after=termios.tcgetattr(self.slave)
            # Darwin sets PENDIN while switching back to canonical input.
            for attrs in (before,after):
                attrs[3] &= ~getattr(termios,"PENDIN",0)
            self.assertEqual(after,before)
            self.assertIn(b"\x1b[?1049l",self.output)
            self.assertNotIn(b"PRIVATE",self.output+p.stderr.read())
        finally:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=4)
            p.stderr.close()
            os.close(self.master)
            os.close(self.slave)

    def finish(self,p,code=0):
        # Continue draining the PTY even during the final redraw.
        deadline=time.monotonic()+4
        while time.monotonic()<deadline:
            if select.select([self.master],[],[],.05)[0]:
                self.output+=os.read(self.master,65536)
            elif p.poll() is not None:
                break
        self.assertEqual(p.poll(),code)

    def expect(self,needle):
        deadline=time.monotonic()+5
        data=b""
        while time.monotonic()<deadline:
            if select.select([self.master],[],[],.1)[0]:
                data+=os.read(self.master,65536)
                if needle in data and (b"\x1b[?2026h" not in data or
                                       data.rfind(b"\x1b[?2026l") > data.rfind(b"\x1b[?2026h")):
                    self.output+=data
                    return
        self.fail((needle,data[-300:]))

    def key(self,key):
        os.write(self.master,key)

    def test_live(self):
        self.frame(0,state())
        with self.terminal("--no-text","--terminal-colors") as p:
            self.expect(b"tax-rules")
            self.assertEqual(self.argv(),["state","--stream","--span","7d"])
            self.resize(39,7)
            self.key(b"\x0c")
            self.expect(b"needs 40")
            self.resize(130,44)
            self.key(b"t\x0c")
            self.expect(b"FLOW")
            self.key(b"q")
            self.finish(p)
            with self.assertRaises(ProcessLookupError):
                os.kill(int((self.d/"pid").read_text()),0)

    def test_many(self):
        roster={"stream":"queues","queues":[{"home":"/"+s,"name":s} for s in ["alpha","beta"]]}
        self.frame(0,roster,state("alpha"),{"stream":"hide","home":"/beta"})
        with self.terminal("--all","--no-text") as p:
            self.expect(b"tax-rules")
            self.assertEqual(self.argv(),["state","--all","--stream","--span","7d"])
            beta=json.loads(json.dumps(state("beta")).replace("tax-rules","new-rates"))
            self.frame(1,beta)
            self.expect(b"beta")
            self.key(b"\t\x0c")
            self.expect(b"tax-rules")
            self.frame(2,{"stream":"hide","home":"/alpha"})
            self.expect(b"new-rat")
            self.key(b"q")
            self.finish(p)

    def test_signal(self):
        self.env["stall"]="yes"
        with self.terminal() as p:
            self.expect(b"Waiting for pefleet")
            self.assertNotIn(b"queue has a daemon",self.output)
            self.assertNotIn(b"NEEDS YOU",self.output)
            for _ in range(100):
                if (self.d/"called").exists():
                    break
                time.sleep(.02)
            self.assertEqual(self.argv(),["state","--stream","--work","--span","7d"])
            p.send_signal(signal.SIGTERM)
            self.finish(p,143)

    def test_missing_stream_support(self):
        self.env["exit"]="17"
        (self.d/"snapshot").write_text("")
        with self.terminal("--all") as p:
            self.finish(p,17)
        self.assertEqual(self.argv(),["state","--all","--stream","--work","--span","7d"])

    def test_stalled_fifo(self):
        os.mkfifo(self.d/"events")
        master,slave=pty.openpty()
        self.addCleanup(os.close,master)
        self.addCleanup(os.close,slave)
        p=subprocess.Popen([self.exe,"top","--from","events"],stdin=slave,stdout=slave,
                           env=self.env,cwd=self.d)
        try:
            # Connect a writer, but never deliver EOF.
            deadline=time.monotonic()+3
            while True:
                try:
                    writer=os.open(self.d/"events",os.O_WRONLY|os.O_NONBLOCK)
                    self.addCleanup(os.close,writer)
                    break
                except OSError:
                    if time.monotonic()>deadline:
                        raise
                    time.sleep(.01)
            p.terminate()
            self.assertEqual(p.wait(2),-signal.SIGTERM)
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()

    def test_switch_does_not_lend_stale_goal(self):
        script(self.exe.with_name("git"),'open("diff","w").close()')
        (self.d/"two").write_text(json.dumps(state("alpha"))+"\n"+json.dumps(state("beta")))
        with self.terminal("--from","two","--no-text") as p:
            self.expect(b"beta")
            self.key(b"\t\x0c")
            self.expect(b"tax-rules")
            self.key(b"\x1b[B\r\x0c")
            self.expect(b"main...topic")
            self.key(b"\td\x0c")
            self.expect(b"tax-rules")
            self.key(b"q")
            self.finish(p)
        self.assertFalse((self.d/"diff").exists())

    def test_file_diff(self):
        self.core.unlink()
        script(self.exe.with_name("git"),'''
import sys,os,json
assert os.getenv("GIT_OPTIONAL_LOCKS")=="0"
with open("diff","a") as f:
    print(json.dumps(sys.argv[1:]),file=f)
sys.exit(int("--quiet" in sys.argv))
''')
        with self.terminal("--from","snapshot","--no-text") as p:
            self.expect(b"tax-rules")
            self.key(b"\x1b[B")
            time.sleep(.15)
            self.key(b"d")
            self.expect(b"Press any key")
            calls=[json.loads(l) for l in (self.d/"diff").read_text().splitlines()]
            self.assertEqual(len(calls),2)
            self.assertEqual(calls[1][:2],["-C","/tmp/test dir"])
            self.assertIn("--no-ext-diff",calls[1])
            self.assertEqual(calls[1][-2:],["main...topic","--"])
            self.key(b"x")
            self.expect(b"tax-rules")
            self.key(b"q")
            self.finish(p)
        self.assertFalse((self.d/"called").exists())

unittest.main()
