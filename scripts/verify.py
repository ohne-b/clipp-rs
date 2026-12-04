"""Windows release integration + process benchmarks, using a fresh per-run engine scope."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess as sp
import tempfile
import threading
import time

from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW, u, window
from winmetrics import Counters, processes, descendants


def hotkey(vk):
    for key in [0x11,0x12,0x10,vk]:
        u.keybd_event(key,0,0,0)
    for key in [vk,0x10,0x12,0x11]:
        u.keybd_event(key,0,2,0)


class Verification(ScopedEngine):
    def __init__(self, bin_dir, *, audio, short):
        super().__init__(bin_dir, audio=audio, short=short)
        self.samples, self.steps = [], []
        self.tools = self.bin / "media"
        if not self.tools.is_dir():
            self.tools = REPO / "tools/media"

    def close_dash(self, crash=False):
        self.steps.append(super().close_dash(crash))

    def cold_launch(self):
        command = [self.bin / "clipp-engine.exe", "--background"]
        launches = [sp.Popen(command, env=self.env) for _ in range(5)]
        owner = wait(lambda: self.cmd("status")["pid"])
        self.engine = next(process for process in launches if process.pid == owner)
        assert all(process.wait(10) == 0 for process in launches if process.pid != owner)
        self.steps.append(dict(event="simultaneous cold engine launches", started=len(launches), owners_remaining=[owner]))

    def probe(self,clip):
        meta=json.loads(sp.check_output([self.tools/"ffprobe.exe","-v","error","-show_streams","-show_format","-of","json",clip["path"]]))
        sp.run([self.tools/"ffmpeg.exe","-hide_banner","-v","error","-xerror","-i",clip["path"],"-f","null","-"],check=True)
        return dict(streams=[dict(codec=s["codec_name"],duration=s.get("duration"),width=s.get("width"),height=s.get("height")) for s in meta["streams"]],
                    duration=float(meta["format"]["duration"]),size=int(meta["format"]["size"]))
    def av_offsets(self,clip,dual=False):
        import array,math
        tool = str(self.tools/"ffmpeg.exe")
        file = clip["path"]
        frames = sp.check_output([tool,"-v","error","-i",file,"-map","0:v:0","-vf",
            "crop=100:80:50:30,scale=1:1,format=gray","-pix_fmt","gray","-f","rawvideo","-"])
        pcm=sp.check_output([tool,"-v","error","-i",file,"-map","0:a:0","-ac","1","-ar","16000","-f","s16le","-"])
        samples=array.array("h");samples.frombytes(pcm)
        # A two-note marker distinguishes our signal from system notification sounds on loopback.
        frequencies=(1337,2347) if dual else (880,)
        n=160
        kernels=[([math.cos(2*math.pi*f*i/16000) for i in range(n)],
                  [math.sin(2*math.pi*f*i/16000) for i in range(n)]) for f in frequencies]
        levels=[]
        for i in range(0,len(samples)-n+1,n):
            block=samples[i:i+n]
            amplitudes=[2/n*math.hypot(sum(x*c for x,c in zip(block,co)),sum(x*s for x,s in zip(block,si))) for co,si in kernels]
            power=sum(x*x for x in block)/n
            fraction=sum(a*a/2 for a in amplitudes)/max(1,power)
            levels.append(min(amplitudes) if fraction>=.5 else 0)
        threshold=max(15,max(levels,default=0)*0.18)
        light=[i/60 for i in range(1,len(frames)) if frames[i]>180>=frames[i-1]]
        tones=[]
        for i in range(1,len(levels)-10):
            if min(levels[i:i+10])>=threshold>levels[i-1] and (not tones or i/100-tones[-1]>.6):
                tones.append(i/100)
        starts=json.loads(sp.check_output([self.tools/"ffprobe.exe","-v","error","-show_entries",
                  "stream=codec_type,start_time","-of","json",file]))["streams"]
        offset={x["codec_type"]:float(x.get("start_time",0)) for x in starts}
        # Markers repeat at 2 s. Pair each onset once, and keep edge-truncated markers explicit.
        free=[t+offset["audio"] for t in tones]
        deltas=[]
        unmatched=[]
        for v in light:
            v+=offset["video"]
            hit=min(free,key=lambda a:abs(a-v)) if free else None
            if hit is None or abs(hit-v)>=1:
                unmatched.append(round(v,3))
            else:
                deltas.append(round(1000*(hit-v)))
                free.remove(hit)
        return dict(video_marker_count=len(light),tone_count=len(tones),audio_minus_video_ms=deltas,
                    unmatched_visual_s=unmatched,unmatched_tone_s=[round(x,3) for x in free],
                    video_markers_s=[round(t+offset["video"],3) for t in light],
                    tone_markers_s=[round(t+offset["audio"],3) for t in tones],
                    frequencies_hz=list(frequencies),method="One-to-one nearest marker within half a cycle. First bright frame versus 100 ms sustained marker detected in 10 ms bins, including player and endpoint latency.")
    def network_snapshot(self):
        tree=processes()
        pids=descendants(self.engine.pid,tree)|descendants(self.dash.pid,tree)
        endpoints={}
        for protocol in ["tcp","udp","tcpv6","udpv6"]:
            count=0
            text=sp.check_output(["netstat","-ano","-p",protocol],text=True,errors="replace",creationflags=NO_WINDOW)
            for line in text.splitlines():
                fields=line.split()
                if fields and fields[0] in ("TCP","UDP") and fields[-1].isdigit() and int(fields[-1]) in pids:
                    count+=1
            endpoints[protocol]=count
        self.steps.append(dict(event="recorder, capture worker and open dashboard network snapshot",endpoints=endpoints))
        assert not any(endpoints.values()), endpoints
    def e2e(self,audio):
        h=self.make_fixture()
        self.dashboard()
        self.configure(f"window:{h}",audio)
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=4)
        self.close_dash()
        before=time.perf_counter()
        hotkey(0x79)
        clip=self.new_clip("clip",set())
        latency=time.perf_counter()-before
        def thumbnail_ready():
            path = self.cmd("detail",id=clip["id"])["thumbnail"]
            return path and Path(path).is_file()
        wait(thumbnail_ready)
        info=self.probe(clip)
        if audio: self.steps.append(dict(event="A/V marker measurement",**self.av_offsets(clip)))
        self.steps.append(dict(event="hotkey with dashboard closed",save_to_index_ms=round(latency*1000),media=info))
        hwnd=self.dashboard(clip["id"])
        surface=wait(lambda:u.FindWindowExW(hwnd,None,None,"Clip playback"))
        wait(lambda:u.IsWindowVisible(surface))
        progress=wait(lambda:u.GetPropW(hwnd,"ClippRS.PlaybackMilliseconds"),12)
        wait(lambda:(u.GetPropW(hwnd,"ClippRS.PlaybackMilliseconds") or 0)>progress+150)
        self.steps.append(dict(event="library playback clock advanced",clip=clip["id"]))
        self.network_snapshot()
        return clip,h
    def restarts(self,clip):
        old={x["id"] for x in self.clips()}
        hotkey(0x7a)
        wait(lambda:self.cmd("status")["capture"]["recording"])
        p=self.engine.pid
        hotkey(0x76)
        for crash in [False,False,True,False,False]:
            self.close_dash(crash)
            s=self.cmd("status")
            assert s["pid"]==p and s["capture"]["recording"]
            self.dashboard()
        other=sp.Popen([self.bin/"clipp-dashboard.exe"],env=self.env)
        other.wait(8)
        assert other.returncode==0 and self.dash.poll() is None
        copies=[sp.Popen([self.bin/"clipp-engine.exe","--background"],env=self.env) for _ in range(4)]
        assert all(child.wait(8)==0 for child in copies)
        ui_tree=descendants(self.dash.pid,processes())
        self.quit()
        assert self.dash.wait(10)==0
        assert not ui_tree & processes().keys()
        self.steps.append(dict(event="tray quit closed the open dashboard and finalized recording",remaining_pids=[]))
        self.dash=None
        self.launch()
        session=self.new_clip("session",old)
        self.steps.append(dict(event="concurrent launch, tray quit during recording, re-index",original_pid=p,session=self.probe(session)))
        assert self.cmd("detail",id=session["id"])["bookmarks_ms"], "Session bookmark missing"
        with tempfile.TemporaryDirectory() as d:
            output=Path(d)/"Original.mp4"
            self.cmd("export",id=clip["id"],path=str(output))
            wait(lambda:output.is_file())
            assert sha(output)==sha(clip["path"])
            prior={x["id"] for x in self.clips()}
            self.cmd("import",path=str(output))
            imported=self.new_clip("import",prior)
            self.cmd("trash",id=imported["id"])
            wait(lambda:any(x["id"]==imported["id"] for x in self.clips(True)))
            self.cmd("restore",id=imported["id"])
            wait(lambda:any(x["id"]==imported["id"] for x in self.clips()))
            self.cmd("import",path=str(output))
            wait(lambda:self.cmd("status")["jobs"]==0)
            assert len([x for x in self.clips() if x["kind"]=="import"])==1
            self.cmd("trash",id=imported["id"])
            wait(lambda:any(x["id"]==imported["id"] for x in self.clips(True)))
            self.cmd("purge",id=imported["id"])
            wait(lambda:not any(x["id"]==imported["id"] for x in self.clips(True)))
            assert output.exists()
            self.steps.append(dict(event="byte-identical export, import, duplicate recognition, trash, restore, purge",sha256=sha(output)))
    def faults(self,h):
        self.configure(f"window:{h}")
        self.cmd("start_session")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=4)
        old={x["id"] for x in self.clips()}
        encoder=self.cmd("status")["capture"]["encoder_pid"]
        self.engine.kill();self.engine.wait()
        wait(lambda:encoder not in processes())
        self.launch()
        recovered=self.new_clip("session",old)
        self.steps.append(dict(event="engine crash, encoder cleanup, recovered open session",media=self.probe(recovered)))
        self.configure(f"window:{h}")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=2)
        u.PostMessageW(h,0x10,0,0)
        self.fixture.wait(8)
        wait(lambda:not self.cmd("status")["capture"]["active"],24)
        self.steps.append(dict(event="selected window closed",diagnostic=self.cmd("status")["last_event"]))
        h=self.make_fixture()
        self.configure(f"window:{h}")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=1)
        self.steps.append(dict(event="capture resumed after selecting replacement"))
        settings=self.cmd("status")["settings"]
        settings["microphone"]="clipp-rs nonexistent endpoint"
        try:
            self.cmd("configure",settings=settings)
        except ValueError:
            pass
        else: raise AssertionError("Unavailable audio endpoint accepted")
        s=self.cmd("status")
        assert s["capture"]["active"] and s["settings"]["microphone"]==""
        self.steps.append(dict(event="missing audio endpoint rejected; previous capture settings restored"))
    def sync_test(self):
        # The synthesized source has sample-aligned 200 ms tone and video flashes every two seconds.
        file=self.root/"sync-source.mp4"
        vid="color=c=0x162334:s=960x540:r=60,drawbox=x=0:y=0:w=240:h=150:color=white:t=fill:enable='lt(mod(t,2),0.2)'"
        snd="aevalsrc=0.10*(sin(2*PI*1337*t)+sin(2*PI*2347*t))*lt(mod(t\\,2)\\,0.2):s=48000"
        sp.run([self.tools/"ffmpeg.exe","-v","error","-f","lavfi","-i",vid,"-f","lavfi","-i",snd,
                "-t","24","-c:v","libx264","-preset","ultrafast","-threads","2","-pix_fmt","yuv420p","-c:a","aac",file],check=True)
        args=["powershell.exe","-NoProfile","-STA","-File",REPO / "scripts/sync-fixture.ps1","-MediaPath",file,"-WindowTitle",self.title]
        self.fixture=sp.Popen(args,env=self.env,creationflags=NO_WINDOW)
        h=wait(lambda:window(self.fixture.pid))
        time.sleep(2)
        self.configure(f"window:{h}",True)
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=14,28)
        start=time.perf_counter()
        self.cmd("save",seconds=12)
        clip=self.new_clip("clip",set())
        elapsed=round((time.perf_counter()-start)*1000)
        measured=self.av_offsets(clip,dual=True)
        self.steps.append(dict(event="authored AV marker capture",source=self.av_offsets({"path":str(file)},dual=True),
                      measurements=measured,media=self.probe(clip),save_to_index_ms=elapsed))
        assert len(measured["audio_minus_video_ms"])>=4 and max(map(abs,measured["audio_minus_video_ms"]))<=100, measured
        assert len(measured["unmatched_visual_s"])<=1 and len(measured["unmatched_tone_s"])<=1, measured
    def still_test(self):
        flag=self.root/"still.flag"
        self.env["CLIPP_FIXTURE_GATE"]=str(flag)
        h=self.make_fixture()
        self.configure(f"window:{h}")
        self.cmd("start_session")
        flag.touch()
        t=time.perf_counter()
        time.sleep(8)
        s=self.cmd("status")["capture"]
        assert s["frames"]>300 and s["duplicated_frames"]>200,s
        start=time.perf_counter()
        self.cmd("save",seconds=3)
        clip=self.new_clip("clip",set(),8)
        elapsed=round((time.perf_counter()-start)*1000)
        self.cmd("bookmark")
        self.cmd("stop_session")
        stop=time.perf_counter()
        session=self.new_clip("session",set())
        clip_info,session_info=self.probe(clip),self.probe(session)
        assert 2.8<clip_info["duration"]<4.2 and session_info["duration"]>=stop-t-0.8
        self.steps.append(dict(event="frozen window retained through replay and bookmarked session",save_to_index_ms=elapsed,
                          clip=clip_info,session=session_info,frozen_capture=s,wall_seconds=round(stop-t,3)))
    def storage_test(self):
        h=self.make_fixture()
        self.configure(f"window:{h}")
        self.cmd("start_session")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=3)
        run=next((self.root/"spool"/"runs").iterdir())
        seq=max(int(p.stem[1:]) for p in run.glob("p*.ts"))+3
        # A directory at FFmpeg's next staging filename forces a real filesystem write failure.
        block=run/f"p{seq:09d}.ts.tmp"
        block.mkdir()
        wait(lambda:not self.cmd("status")["capture"]["active"],18)
        session=self.new_clip("session",set())
        self.steps.append(dict(event="segment write failure, preserved session prefix",
                          blocked_segment=seq,media=self.probe(session),notice=self.cmd("status")["last_event"]))
        self.configure(f"window:{h}")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=2)
        self.steps.append(dict(event="new run resumed after write failure"))
    def microphone_test(self):
        h=self.make_fixture()
        choices=self.cmd("sources")["microphones"]
        selectable=[c for c in choices if c["id"] not in ("","default")]
        if not selectable:
            self.steps.append(dict(event="no microphone endpoint available"));return
        settings=self.cmd("status")["settings"]
        settings.update(target=f"window:{h}",desktop_audio="default",microphone=selectable[0]["id"],replay_enabled=True)
        self.cmd("configure",settings=settings)
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=3)
        self.cmd("save",seconds=2)
        clip=self.new_clip("clip",set())
        media=self.probe(clip)
        assert any(s["codec"]=="aac" for s in media["streams"])
        self.steps.append(dict(event="selected input endpoint plus default loopback",available_microphones=len(selectable),media=media))
    def display_test(self):
        h=self.make_fixture()
        self.configure("display:0")
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=2)
        self.cmd("save",seconds=2)
        clip=self.new_clip("clip",set())
        self.steps.append(dict(event="primary monitor captured and decoded",media=self.probe(clip)))
    def software_test(self):
        h=self.make_fixture()
        settings=self.cmd("status")["settings"]
        settings.update(target=f"window:{h}",width=640,height=360,fps=30,bitrate_kbps=2000,
                        replay_seconds=3,desktop_audio="",microphone="",replay_enabled=True,encoder="software")
        self.cmd("configure",settings=settings)
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=2)
        state=self.cmd("status")["capture"]
        assert state["encoder"]=="software",state
        self.cmd("save",seconds=2)
        info=self.probe(self.new_clip("clip",set()))
        assert any((s["codec"],s["width"],s["height"])==("h264",640,360) for s in info["streams"]),info
        self.steps.append(dict(event="explicit software H.264 encode and decode",capture=state,media=info))
        self.cmd("start_session")
        wait(lambda:self.cmd("status")["capture"]["frames"]>=state["frames"]+120)
        pid=self.cmd("status")["capture"]["encoder_pid"]
        assert processes().get(pid)==(self.engine.pid,"clipp-engine.exe")
        os.kill(pid,signal.SIGTERM)
        wait(lambda:not self.cmd("status")["capture"]["active"])
        session=self.probe(self.new_clip("session",set()))
        assert session["duration"]>=1 and self.cmd("status")["pid"]==self.engine.pid
        self.cmd("configure",settings=settings)
        wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=1)
        self.steps.append(dict(event="capture worker loss, controller survived, recording recovered and capture restarted",
                               owner_pid=self.engine.pid,lost_worker_pid=pid,media=session))
    def bench(self,seconds):
        self.env["CLIPP_FIXTURE_GATE"]=str(self.root/"still.flag")
        h=self.make_fixture()
        cts=Counters()
        def stage(name,length,interval=1.0):
            start=time.perf_counter()
            cts.sample(self.engine.pid)
            while time.perf_counter()-start < length:
                time.sleep(interval)
                s=self.cmd("status")["capture"]
                rows=cts.sample(self.engine.pid)
                self.samples.append(dict(stage=name,t=round(time.perf_counter()-start,2),capture=s,processes=rows))
        try:
            stage("dashboard closed, idle engine",10)
            (self.root/"still.flag").touch()
            self.configure(f"window:{h}",self.audio)
            wait(lambda:self.cmd("status")["capture"]["buffered_seconds"]>=2)
            stage("idle capture of static window",10)
            (self.root/"still.flag").unlink()
            stage("1080p60 replay",max(40,seconds//3))
            self.cmd("start_session")
            stage("1080p60 session and replay",seconds)
            before=time.perf_counter()
            hotkey(0x79)
            ready=[]
            def saved():
                clip=self.new_clip("clip",set())
                ready.append((clip,round((time.perf_counter()-before)*1000)))
            observer=threading.Thread(target=saved)
            observer.start()
            stage("save 30s during session",3,0.08)
            observer.join(40)
            clip,latency=ready[0]
            self.steps.append(dict(event="30s replay export during session",save_to_index_ms=latency,media=self.probe(clip)))
            self.cmd("stop_session")
            session=self.new_clip("session",set())
            self.steps.append(dict(event="full session finalization",media=self.probe(session)))
        finally: cts.close()

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode",choices=["smoke","bench","sync","display","still","microphone","storage","software"])
    p.add_argument("--bin",type=Path,default=REPO/"target/release")
    p.add_argument("--report",type=Path,required=True)
    p.add_argument("--seconds",type=int,default=180)
    p.add_argument("--audio",action="store_true",help="exercise default loopback and play a quiet test pulse")
    p.add_argument("--keep",action="store_true",help="keep the isolated test library")
    args=p.parse_args()
    lab=Verification(args.bin, audio=args.audio, short=args.mode=="smoke")
    result={"scope":lab.scope,"steps":lab.steps,"samples":lab.samples,
            "binaries":{f:sha(lab.bin/f) for f in ["clipp-engine.exe","clipp-dashboard.exe"] if (lab.bin/f).exists()},
            "run":dict(mode=args.mode,audio_flag=args.audio,session_seconds=args.seconds if args.mode=="bench" else None)}
    try:
        if lab.short: lab.cold_launch()
        else: lab.launch()
        result["initial_pid"]=lab.engine.pid
        if lab.short:
            clip,hwnd=lab.e2e(args.audio)
            lab.restarts(clip)
            lab.faults(hwnd)
        elif args.mode=="sync":lab.sync_test()
        elif args.mode=="display":lab.display_test()
        elif args.mode=="still":lab.still_test()
        elif args.mode=="microphone":lab.microphone_test()
        elif args.mode=="storage":lab.storage_test()
        elif args.mode=="software":lab.software_test()
        else:lab.bench(args.seconds)
        result["passed"]=True
    except Exception as e:
        result["error"]=str(e)
        raise
    finally:
        try:
            args.report.parent.mkdir(parents=True,exist_ok=True)
            args.report.write_text(json.dumps(result,indent=2),encoding="utf-8")
        finally:
            lab.clean(args.keep)
