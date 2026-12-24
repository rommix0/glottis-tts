"""NVDA driver for the Glottis synthesizer: turns NVDA's speech sequences into text with marks for
glottis_nvda.dll, and plays what it reads back on a thread of its own."""
import ctypes
import os
import queue
import threading
from collections import OrderedDict

import config
import nvwave
from autoSettingsUtils.driverSetting import BooleanDriverSetting, NumericDriverSetting
from logHandler import log
from speech.commands import BreakCommand, IndexCommand, LangChangeCommand, PitchCommand, RateCommand, VolumeCommand
from synthDriverHandler import SynthDriver as BaseDriver, VoiceInfo, synthDoneSpeaking, synthIndexReached

DLL_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'glottis_nvda.dll')
VOICE_NAMES = ['Male', 'Large head', 'Female', 'Child', 'Giant', 'Deep voice, tiny head', 'Pulled apart', 'Shaky']
LANGUAGES = ['en', 'es']    # in the synthesizer's order
SPANISH_ID = 'es-'          # starts a Spanish voice's id; an English one is only the voice's number
MAX_PAUSE_MS = 60000        # the longest [[pause]] the synthesizer takes

# the rate slider runs from half to four times normal speed, the same ratio at each step
MIN_RATE = 0.5
RATE_SPAN = 8.0
# the head size slider goes this many times smaller and bigger than the voice's own
MAX_HEAD_SIZE = 1.3

# the letters beyond ASCII that Spanish has a name for, each with what is said after it: "á" alone sounds like "a"
SPANISH_LETTERS = {**dict.fromkeys('áéíóú', ' con acento'), 'ü': ' con diéresis', 'ñ': ''}

# control characters end the text or start a command in the synthesizer
CONTROLS = {c: ' ' for c in range(0x20)}

# each command that scales a slider from its place in the text on
PROSODY = {PitchCommand: 'pitch', RateCommand: 'rate', VolumeCommand: 'volume'}


class Settings(ctypes.Structure):
    """How to say a text: the same fields as Settings in the DLL's lib.rs."""
    _fields_ = [
        ('voice', ctypes.c_uint32),
        ('language', ctypes.c_uint32),
        ('rate', ctypes.c_float),
        ('pitch', ctypes.c_float),
        ('inflection', ctypes.c_float),
        ('head_size', ctypes.c_float),
        ('breathiness', ctypes.c_float),
        ('volume', ctypes.c_float),
        ('whisper', ctypes.c_bool),
        ('keep_pause', ctypes.c_bool),
    ]


def load_dll():
    dll = ctypes.CDLL(DLL_PATH)
    dll.glottis_sample_rate.restype = ctypes.c_uint32
    dll.glottis_chunk_size.restype = ctypes.c_size_t
    dll.glottis_open.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(Settings)]
    dll.glottis_open.restype = ctypes.c_void_p
    dll.glottis_read.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_int16), ctypes.POINTER(ctypes.c_int64)]
    dll.glottis_read.restype = ctypes.c_ssize_t
    dll.glottis_close.argtypes = [ctypes.c_void_p]
    dll.glottis_close.restype = None
    return dll


def spoken_text(text, language):
    """Text from the screen as the synthesizer is to read it."""
    letter = text.strip()
    if len(letter) == 1 and letter.isascii() and letter.isalnum():
        return '[[spell %s]]' % letter      # "a" by its name, not as the article
    if language == 'es' and letter.lower() in SPANISH_LETTERS:
        return '[[spell %s]]%s' % (letter, SPANISH_LETTERS[letter.lower()])
    # nothing in it may start a command
    return text.translate(CONTROLS).replace('[[', r'\[[')


class SynthDriver(BaseDriver):
    name = 'glottis'
    description = 'Glottis'

    supportedSettings = (
        BaseDriver.VoiceSetting(),
        BaseDriver.RateSetting(),
        BaseDriver.PitchSetting(),
        BaseDriver.InflectionSetting(),
        BaseDriver.VolumeSetting(),
        NumericDriverSetting('headSize', '&Head size', availableInSettingsRing=True),
        NumericDriverSetting('breathiness', '&Breathiness', availableInSettingsRing=True),
        BooleanDriverSetting('whisper', '&Whisper', availableInSettingsRing=True),
    )
    supportedCommands = {IndexCommand, BreakCommand, LangChangeCommand, PitchCommand, RateCommand, VolumeCommand}
    supportedNotifications = {synthIndexReached, synthDoneSpeaking}

    @classmethod
    def check(cls):
        return os.path.isfile(DLL_PATH)

    def __init__(self):
        super().__init__()
        self._voice = '0'
        self._rate = 33         # about normal speed
        self._pitch = 50
        self._inflection = 50
        self._volume = 100
        self._headSize = 50
        self._breathiness = 50
        self._whisper = False
        self._dll = load_dll()
        self._samples = (ctypes.c_int16 * self._dll.glottis_chunk_size())()
        self._player = nvwave.WavePlayer(
            channels=1,
            samplesPerSec=self._dll.glottis_sample_rate(),
            bitsPerSample=16,
            outputDevice=config.conf['audio']['outputDevice'],
        )
        self._cancels = 0       # cancels so far: a job from before the last one is stale
        self._jobs = queue.Queue()
        self._thread = threading.Thread(target=self._run, name='glottis', daemon=True)
        self._thread.start()

    def terminate(self):
        self.cancel()
        self._jobs.put(None)
        self._thread.join()
        self._player.close()
        super().terminate()

    def speak(self, speechSequence):
        self._jobs.put((self._cancels, self._parts(speechSequence)))

    def cancel(self):
        self._cancels += 1
        self._player.stop()

    def pause(self, switch):
        self._player.pause(switch)

    def _parts(self, sequence):
        """The sequence as (text, settings) pairs: a change of language, pitch, rate or volume
        starts a new one. Other commands are left out."""
        parts = []
        text = []
        scale = {}
        language = self._voice_language()
        keep_pause = False

        def end_part():
            if text:
                parts.append((' '.join(text), self._settings(language, scale, keep_pause)))
                text.clear()

        for item in sequence:
            if isinstance(item, str):
                text.append(spoken_text(item, language))
                keep_pause = item.rstrip().endswith(('.', '!', '?'))
            elif isinstance(item, IndexCommand):
                text.append('[[mark %d]]' % item.index)
            elif isinstance(item, BreakCommand):
                text.append('[[pause %d]]' % min(item.time, MAX_PAUSE_MS))
            elif isinstance(item, LangChangeCommand):
                wanted = self._supported_language(item.lang)
                if wanted != language:      # a needless new part would break the sentence
                    end_part()
                    language = wanted
            elif type(item) in PROSODY:
                end_part()
                scale[PROSODY[type(item)]] = item.multiplier
        end_part()
        return parts

    def _voice_language(self):
        return 'es' if self._voice.startswith(SPANISH_ID) else 'en'

    def _supported_language(self, code):
        """The language of a code such as es_MX; the voice's own for None and languages not spoken here."""
        language = (code or '').replace('-', '_').split('_')[0].lower()
        return language if language in LANGUAGES else self._voice_language()

    def _settings(self, language, scale, keep_pause):
        def slider(setting):
            return min(max(getattr(self, '_' + setting) * scale.get(setting, 1), 0), 100)
        return Settings(
            voice=int(self._voice.removeprefix(SPANISH_ID)),
            language=LANGUAGES.index(language),
            rate=MIN_RATE * RATE_SPAN ** (slider('rate') / 100),
            pitch=2 ** ((slider('pitch') - 50) / 50),
            inflection=self._inflection / 50,
            head_size=MAX_HEAD_SIZE ** ((self._headSize - 50) / 50),
            breathiness=(self._breathiness - 50) / 50,
            volume=slider('volume') / 100,
            whisper=self._whisper,
            keep_pause=keep_pause,
        )

    def _run(self):
        while (job := self._jobs.get()) is not None:
            try:
                self._play(*job)
            except Exception:
                log.error('glottis: speech failed', exc_info=True)

    def _play(self, started, parts):
        """Say a sequence to its end, or until a cancel after it started."""
        for text, settings in parts:
            if not self._play_part(started, text, settings):
                return
        self._player.idle()
        if started == self._cancels:
            synthDoneSpeaking.notify(synth=self)

    def _play_part(self, started, text, settings):
        """Say one text; False if it was cancelled."""
        data = text.encode('utf-8', 'ignore')
        mark = ctypes.c_int64()
        stream = self._dll.glottis_open(data, len(data), ctypes.byref(settings))
        try:
            while started == self._cancels:
                count = self._dll.glottis_read(stream, self._samples, ctypes.byref(mark))
                if count < 0:
                    return True
                self._feed(count, mark.value)
        finally:
            self._dll.glottis_close(stream)
        # a cancel between the check and the feed leaves one chunk playing
        self._player.stop()
        return False

    def _feed(self, count, mark):
        samples = ctypes.string_at(self._samples, count * 2)
        on_done = None
        if mark >= 0:
            on_done = lambda: synthIndexReached.notify(synth=self, index=mark)
        self._player.feed(samples, onDone=on_done)

    def _getAvailableVoices(self):
        voices = OrderedDict()
        for n, name in enumerate(VOICE_NAMES):
            voices[str(n)] = VoiceInfo(str(n), name, 'en')
        for n, name in enumerate(VOICE_NAMES):
            voice_id = SPANISH_ID + str(n)
            voices[voice_id] = VoiceInfo(voice_id, name + ' (Spanish)', 'es')
        return voices

    def _get_voice(self):
        return self._voice

    def _set_voice(self, value):
        if value in self.availableVoices:
            self._voice = value

    def _get_rate(self):
        return self._rate

    def _set_rate(self, value):
        self._rate = value

    def _get_pitch(self):
        return self._pitch

    def _set_pitch(self, value):
        self._pitch = value

    def _get_inflection(self):
        return self._inflection

    def _set_inflection(self, value):
        self._inflection = value

    def _get_volume(self):
        return self._volume

    def _set_volume(self, value):
        self._volume = value

    def _get_headSize(self):
        return self._headSize

    def _set_headSize(self, value):
        self._headSize = value

    def _get_breathiness(self):
        return self._breathiness

    def _set_breathiness(self, value):
        self._breathiness = value

    def _get_whisper(self):
        return self._whisper

    def _set_whisper(self, value):
        self._whisper = value
