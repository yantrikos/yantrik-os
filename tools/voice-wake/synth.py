# SPDX-License-Identifier: MIT
"""Generate local, synthetic waveforms only. Requires libflite 2.2 and NumPy."""
import ctypes as c
from functools import lru_cache
import numpy as np


class Wave(c.Structure):
    _fields_ = [('type', c.c_char_p), ('rate', c.c_int), ('n', c.c_int),
                ('channels', c.c_int), ('samples', c.POINTER(c.c_short))]


lib = c.CDLL("libflite.so.1", mode=c.RTLD_GLOBAL)
lib.flite_init()
lib.flite_text_to_wave.argtypes = [c.c_char_p, c.c_void_p]
lib.flite_text_to_wave.restype = c.POINTER(Wave)
lib.delete_wave.argtypes = [c.POINTER(Wave)]
lib.delete_wave.restype = None


@lru_cache(None)
def speaker(name):
    register = getattr(c.CDLL(f"libflite_cmu_us_{name}.so.1"), f"register_cmu_us_{name}")
    register.restype = c.c_void_p
    return register(None)


@lru_cache(None)
def speak(name, text):
    w = lib.flite_text_to_wave(text.encode("ascii"), speaker(name))
    try:
        assert w.contents.channels == 1 and w.contents.rate == 16000
        pcm = np.ctypeslib.as_array(w.contents.samples, shape=(w.contents.n,)).astype('f')
    finally:
        lib.delete_wave(w)
    pcm /= max(abs(pcm).max(), 1)
    active = np.where(abs(pcm) > .019)[0]
    return pcm[max(0, active[0]-160):active[-1]+160].copy()


if __name__ == '__main__':
    # Optional CI fixture. No live input.
    np.clip(speak('slt', 'Yan trick')*16383, -32767, 32767).astype('<i2').tofile('yan-trick.pcm')
