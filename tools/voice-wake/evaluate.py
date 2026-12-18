# SPDX-License-Identifier: MIT
"""Stream test material to the isolated scorer. Never connects to the desktop."""
import sys
import subprocess
from train import *


def measure(program, label, x, rate=16000):
    pcm = np.clip(x*.45, -1, 1)
    run = subprocess.run([program, str(rate), "--frames"], input=(pcm*32767).astype('<i2').tobytes(),
                         stdout=subprocess.PIPE, check=True)
    scores = np.frombuffer(run.stdout,dtype='<f4')
    print(label, len(scores), flush=True)
    return scores


def background(voice, kind, seconds):
    x = np.zeros(seconds*16000, dtype='f')
    if kind != 'keys':
        at = 0
        while at < len(x):
            s = speed(speak(voice,random.choice(TEST)),random.uniform(.83,1.22))
            add(x, s, at)
            if kind == 'tv':
                add(x, s*.31, at+613)
                add(x, speak(random.choice(['slt','awb']),random.choice(SAY))*.24, at+421)
            at += len(s)+random.randint(500,4400)
    else:
        for i in range(seconds):
            clicks(x[i*16000:(i+1)*16000])
    return x+np.random.randn(len(x))*.003


def run(program,voice):
    random.seed(SEED+1)
    np.random.seed(SEED+1)
    # One trial per 3 second slot. Fill the entire context before each word.
    trials = []
    ends = []
    for phrase in WORDS:
        for rate in [.85, .95, 1., 1.10, 1.20]:
            for command in ['', 'Open my notes.']:
                trial = np.zeros(48000, dtype='f')
                word = speed(speak(voice,phrase),rate)
                start = 16100+random.randrange(320)
                add(trial, word, start)
                end = start+len(word)
                if command:
                    add(trial,speak(voice,command),end)
                trials.append(trial+np.random.randn(len(trial))*.002)
                ends.append(end)
    scores = measure(program,voice,np.concatenate(trials))
    bg = [measure(program,tag,background(voice,tag,300)) for tag in ['speech','tv','keys']]
    for threshold in (3,4,5,6,7):
        miss = [0,0]
        delay = []
        for i,end in enumerate(ends):
            hits = np.where(scores[i*150+45:i*150+125]>=threshold)[0]
            if len(hits):
                delay.append((hits[0]+45)*20+32-end/16)
            else:
                miss[i%2]+=1
        counts=[]
        for group in bg:
            last = -100
            n = 0
            for h in np.where(group>=threshold)[0]:
                if h-last >= 100:
                    last=h
                    n+=1
            counts.append(n)
        print(voice,threshold,miss,counts,np.round(np.percentile(delay,[5,50,95])) if delay else [])


if __name__=='__main__':
    for voice in ['rms', 'kal16', 'awb', 'slt']:
        run(sys.argv[1], voice)
