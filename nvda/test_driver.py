"""Run the packed add-on's driver against stand-ins for the screen reader's modules and check what it plays.

usage: python tools/build_nvda.py && python nvda/test_driver.py      (64-bit Python)
"""
import glob
import importlib.util
import os
import sys
import tempfile
import threading
import time
import types
import unittest
import zipfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))


class Action:
    def __init__(self):
        self.calls = []

    def notify(self, **kwargs):
        self.calls.append(kwargs)


class Player:
    """Plays instantly, or in step with the clock when told to."""
    def __init__(self, **kwargs):
        self.rate = kwargs['samplesPerSec']
        self.real_time = False
        self.stopped = threading.Event()
        self.audio = b''

    def feed(self, data, size=None, onDone=None):
        self.stopped.clear()
        self.audio += data
        if self.real_time:
            self.stopped.wait(len(data) / 2 / self.rate)
        if onDone and not self.stopped.is_set():
            onDone()

    def stop(self):
        self.stopped.set()

    def idle(self): pass
    def pause(self, switch): pass
    def close(self): pass


class BaseDriver:
    def __init__(self): pass
    def terminate(self): pass

    @property
    def availableVoices(self):
        return self._getAvailableVoices()


for setting in ['Voice', 'Rate', 'Pitch', 'Inflection', 'Volume']:
    setattr(BaseDriver, setting + 'Setting', classmethod(lambda cls: None))


class Index:
    def __init__(self, index): self.index = index


class Break:
    def __init__(self, time): self.time = time


class LangChange:
    def __init__(self, lang): self.lang = lang


class Pitch:
    def __init__(self, multiplier=1): self.multiplier = multiplier


class Rate(Pitch): pass
class Volume(Pitch): pass


def add_module(name, **members):
    module = types.ModuleType(name)
    module.__dict__.update(members)
    sys.modules[name] = module
    return module


handler = add_module('synthDriverHandler', SynthDriver=BaseDriver, synthIndexReached=Action(),
                     synthDoneSpeaking=Action(), VoiceInfo=lambda *args: args)
add_module('config', conf={'audio': {'outputDevice': 'default'}})
add_module('nvwave', WavePlayer=Player)
add_module('autoSettingsUtils')
add_module('autoSettingsUtils.driverSetting', BooleanDriverSetting=lambda *args, **kwargs: None,
           NumericDriverSetting=lambda *args, **kwargs: None)
errors = []
add_module('logHandler', log=types.SimpleNamespace(
    error=lambda *args, **kwargs: errors.append(args)))
add_module('speech')
add_module('speech.commands', IndexCommand=Index, BreakCommand=Break, LangChangeCommand=LangChange,
           PitchCommand=Pitch, RateCommand=Rate, VolumeCommand=Volume)


def load_driver(folder):
    addon = max(glob.glob(os.path.join(ROOT, 'dist', '*.nvda-addon')), key=os.path.getmtime)
    with zipfile.ZipFile(addon) as z:
        z.extractall(folder)
    spec = importlib.util.spec_from_file_location('glottis', os.path.join(folder, 'synthDrivers', 'glottis.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class DriverTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # the loaded DLL can't be deleted until the process ends
        cls.folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        cls.driver = load_driver(cls.folder.name)

    def setUp(self):
        errors.clear()
        handler.synthIndexReached.calls.clear()
        handler.synthDoneSpeaking.calls.clear()
        self.synth = self.driver.SynthDriver()

    def tearDown(self):
        self.synth.terminate()
        self.assertEqual(errors, [])

    def say(self, *sequence):
        """Speak to the end; returns the audio."""
        done = len(handler.synthDoneSpeaking.calls)
        self.synth._player.audio = b''
        self.synth.speak(list(sequence))
        self.wait(lambda: len(handler.synthDoneSpeaking.calls) > done)
        return self.synth._player.audio

    def wait(self, condition):
        end = time.time() + 5
        while not condition():
            self.assertLess(time.time(), end, 'timed out')
            time.sleep(0.005)

    def indexes(self):
        return [call['index'] for call in handler.synthIndexReached.calls]

    def test_reports_every_index_then_the_end(self):
        self.assertTrue(self.say(Index(1), 'Hello there.', Index(2), 'More', Index(3)))
        self.assertEqual(self.indexes(), [1, 2, 3])
        self.assertEqual(len(handler.synthDoneSpeaking.calls), 1)

    def test_a_silent_sequence_still_ends(self):
        self.assertEqual(self.say(Index(4)), b'')
        self.assertEqual(self.say(''), b'')
        self.assertEqual(self.say(), b'')
        self.assertEqual(self.indexes(), [4])

    def test_other_speech_commands_are_left_out(self):
        self.assertEqual(self.say(object(), 'Hello.'), self.say('Hello.'))

    def test_commands_on_the_screen_are_not_obeyed(self):
        self.assertEqual(self.say('go [[voice 3]] now'), self.say('go voice 3]] now'))
        self.assertTrue(self.say('a\x00b \x01rate 2\x02 \ud800 [[[[ \\[[ caf\xe9 \U0001f600'))

    def test_a_capital_is_higher_then_the_pitch_returns(self):
        plain = self.say('b')
        self.assertNotEqual(self.say(Pitch(1.6), 'b', Pitch()), plain)
        self.assertEqual(self.say(Pitch(1.6), Pitch(), 'b'), plain)

    def test_sliders_reach_both_ends(self):
        text = 'The quick brown fox.'
        lengths = []
        for value in [0, 50, 100]:
            self.synth._set_rate(value)
            lengths.append(len(self.say(text)))
        self.assertGreater(lengths[0], lengths[1] * 2)
        self.assertGreater(lengths[1], lengths[2] * 2)
        for value in [0, 100]:
            self.synth._set_pitch(value)
            self.synth._set_inflection(value)
            self.synth._set_headSize(value)
            self.synth._set_breathiness(value)
            self.assertTrue(self.say(text))
        self.synth._set_volume(0)
        self.assertFalse(any(self.say(text)))

    def test_each_voice_shape_setting_is_heard(self):
        plain = self.say('Hello.')
        for name, value, default in [('headSize', 80, 50), ('breathiness', 80, 50), ('whisper', True, False)]:
            setting = getattr(self.synth, '_set_' + name)
            setting(value)
            self.assertNotEqual(self.say('Hello.'), plain, name)
            setting(default)
            self.assertEqual(self.say('Hello.'), plain, name)

    def test_every_voice_speaks_differently(self):
        heard = set()
        for voice in self.synth.availableVoices:
            self.synth._set_voice(voice)
            heard.add(self.say('Hello.'))
        self.assertEqual(len(heard), 16)

    def test_a_spanish_voice_reads_spanish(self):
        english = self.say('Son 5.')
        self.synth._set_voice('es-0')
        self.assertNotEqual(self.say('Son 5.'), english)
        self.assertEqual(self.say('Son 5.'), self.say('Son cinco.'))

    def test_a_spanish_letter_is_read_by_its_name(self):
        self.synth._set_voice('es-0')
        self.assertEqual(self.say('ñ'), self.say('eñe'))
        self.assertEqual(self.say('Á'), self.say('á con acento'))
        self.assertEqual(self.say('ü'), self.say('ú con diéresis'))

    def test_a_language_change_keeps_the_voice(self):
        self.synth._set_voice('es-2')
        spanish = self.say('Hola.')
        self.synth._set_voice('2')
        english = self.say('Hello.')
        self.assertEqual(self.say(LangChange('es_MX'), 'Hola.', LangChange(None), 'Hello.'), spanish + english)

    def test_a_change_to_the_same_or_an_unknown_language_is_not_heard(self):
        plain = self.say('One two.')
        self.assertEqual(self.say('One', LangChange('en_GB'), LangChange('fr'), 'two.'), plain)

    def test_a_cancel_stops_at_once_and_reports_nothing(self):
        self.synth._player.real_time = True
        self.synth.speak(['This is a long sentence that will be cut off well before its end.', Index(9)])
        self.synth.speak(['Nor will this one be heard.', Index(10)])
        self.wait(lambda: self.synth._player.audio)
        self.synth.cancel()
        time.sleep(0.15)
        played = len(self.synth._player.audio)
        time.sleep(0.15)
        self.assertEqual(len(self.synth._player.audio), played)
        self.assertEqual(self.indexes(), [])
        self.assertEqual(handler.synthDoneSpeaking.calls, [])
        self.say('Still alive', Index(11))
        self.assertEqual(self.indexes(), [11])


if __name__ == '__main__':
    unittest.main()
