# HOW TO USE GLOTTIS (src/lib.rs)

glottis turns English or Spanish text into speech: mono, signed 16-bit samples at
SAMPLE_RATE (22050 Hz). It is a no_std library that needs only an allocator,
so the same code runs on a desktop, or on a microcontroller with an FPU.

## 1. ADD IT
In your Cargo.toml:

    [dependencies]
    glottis = "1.3"

For 44100 Hz output (a music host, a plugin), turn on the rate-44100 feature:

    glottis = { version = "1.3", features = ["rate-44100"] }

SAMPLE_RATE is then 44100. The voice sounds the same as at 22050 Hz, with nothing
above 11 kHz, and the DSP does twice the work, so keep 22050 Hz on a small chip.
The feature applies to the whole program: if any crate turns it on, every user of
glottis in that program gets 44100 Hz.

## 2. SPEAK SOME TEXT
Implement WriteSample for wherever the samples should go, then call synthesize:

    use std::{convert::Infallible, pin::pin, task::{Context, Poll, Waker}};
    use glottis::{SAMPLE_RATE, WriteSample, synthesize};

    struct Samples(Vec<i16>);

    impl WriteSample for Samples {
        type Error = Infallible;

        async fn write_sample(&mut self, sample: i16) -> Result<(), Infallible> {
            self.0.push(sample);
            Ok(())
        }
    }

    // synthesize is async; with a writer that never waits, polling it
    // to the end is all a runtime has to do
    fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(r) = f.as_mut().poll(&mut cx) { return r; }
        }
    }

    fn main() {
        let mut out = Samples(Vec::new());
        let Ok(()) = block_on(synthesize("Hello, world.", &mut out));
        println!("{} samples at {} Hz", out.0.len(), SAMPLE_RATE);
    }

synthesize takes the writer by value; pass &mut writer to keep it afterwards.

Writers that wait or fail:

  - write_sample may wait, for example until an audio device has room. The
    synthesis pauses with it, so samples can stream to a sound card as they
    are made, in any async runtime.
  - An error from write_sample stops the synthesis, and synthesize returns it.
  - Dropping the future stops the synthesis too.

## 3. VOICE AND SPEAKING RATE
Speaker gives the settings that synthesize leaves at their defaults:

    use glottis::{Speaker, VOICES};

    let mut sp = Speaker::new();
    sp.rate = 1.2;                          // 0.5 (slow) to 4.0 (fast)
    sp.set_voice(VOICES[2]);
    let Ok(()) = block_on(sp.synthesize("Hello again.", &mut out));

A Speaker can say several texts in a row. They run on as one stream: only the
first starts with the short lead-in silence, the segment numbers keep
counting, and the voice carries on where it left off. Use a new Speaker to
start fresh.

The voices:

    0  male voice (the default)
    1  large head
    2  female
    3  child
    4  giant
    5  deep voice, tiny head
    6  pulled apart
    7  shaky

A voice of your own starts as a copy of one of these, with its fields changed:

    let mut low = VOICES[0];
    low.f0 = 80.0;                          // pitch, in percent of the male voice's
    sp.set_voice(low);

Any voice can whisper: breath takes the place of the voicing, with the same
words, timing and vowels.

    sp.set_whisper(true);

## 4. TEXT INPUT
  - Plain English. The text normalizer spells out numbers, money, times,
    common titles such as "Dr." and symbols such as "&". normalize(text)
    shows what it makes of a text.
  - Sentences end at ".", "?" or "!". A question mark gives a yes/no rising
    ending (questions starting with a question word fall), "!" a livelier
    contour, and commas a rise and a short pause.
  - Inline commands in double square brackets change the speech where they
    stand, and hold until changed (into later speak calls on the same
    Speaker too):

      [[pause 300]]           silence in ms; inside a sentence a phrase break
      [[rate 1.5]]            speaking rate, 0.5 to 4, from the next word on
      [[voice 2]]             voice 0 to 7, from the next word on
      [[mark 5]]              tells a SpeechSink when the next word starts
      [[f1 110]] to [[f4 90]] a formant (f4: F4 and up) at this percent of
                              the male voice's, 50 to 200; f4 stops short
                              of where it would run into the voice's F3
      [[spell NASA]]          letters and digits one by one
      [[ph hh ax0 l ow1]]     words in phones, a stress digit on vowels,
                              "/" between words, "_" a pause

    In [[ph]] a phone may take <ms>, <ms,key> or <,key>: its length, and a
    MIDI key (60 is middle C) it is sung on:
    [[ph hh<60,67> ae1<350,67> p<50,67> iy0<300,67>]]. A command that can't be
    read is left out (trace reports it); \[[ writes a [[ that starts none.

### Spanish
A Speaker reads English until told otherwise. set_language takes effect from the
next speak or synthesize call, so one Speaker can switch between texts, but not
inside one:

    use glottis::{Language, Speaker};

    let mut sp = Speaker::new();
    sp.set_language(Language::Spanish);
    let Ok(()) = block_on(sp.synthesize("Hola, ¿cómo está usted?", &mut out));

  - The accent is Latin American: z and soft c are said like s. Words are read
    by their spelling, so write the accents ("esta" and "está" differ).
  - Numbers, dates (day/month/year), times, money, common units and
    abbreviations such as "Sra." are read as words. A dot or comma before
    exactly three digits marks thousands, any other the decimals: 1.500 and
    1,500 are both "mil quinientos". "$" is read as pesos, "US$" as dollars.
    192.168.1.1 is read part by part, 3/4 as "tres cuartos", 24/7 with "barra".
  - A text of one symbol says its name: "?" is "cierra interrogación".
  - normalize_in(Language::Spanish, text) shows what it makes of a text.
  - Every voice, the rate, whispering and the inline commands work as in
    English. [[spell ONU]] uses the Spanish letter names, and section 6 lists
    the Spanish phones for [[ph]].
  - Not read well yet: Roman numerals ("siglo XXI"), initials ("J. García"),
    acronyms that need spelling ("DNI"), phone numbers and ranges ("10-20").
    Write them out, or use [[spell]].
  - Singer sings in Spanish too, see section 7.

## 5. FLOAT SAMPLES AND TIMING (LIP SYNC)
Speaker::speak with your own SpeechSink gives more than 16-bit samples: each
sample as an f32 (-1 to 1), the index of the segment (phone) it belongs to,
and, with sp.trace = true, a text line per word and segment describing its
plan. Call finish after the last speak to play out the end:

    use glottis::{SpeechSink, Speaker};

    struct Floats { x: Vec<f32>, seg: Vec<usize> }

    impl SpeechSink for Floats {
        type Error = Infallible;

        async fn sample(&mut self, x: f32, seg: usize) -> Result<(), Infallible> {
            self.x.push(x);
            self.seg.push(seg);
            Ok(())
        }

        fn trace(&mut self, line: &str) { println!("{line}"); }
    }

    let mut sp = Speaker::new();
    sp.trace = true;
    let mut out = Floats { x: Vec::new(), seg: Vec::new() };
    let Ok(()) = block_on(async {
        sp.speak("Hello.", &mut out).await?;
        sp.finish(&mut out).await
    });

The segment indices line up with the seg= field of the TRACE lines, which also
give each segment's phone (see the phone list in section 6) and stress, enough
to drive lip sync. to_i16 converts a float sample the way synthesize does.

A [[mark 5]] in the text calls mark(5, seg) on the sink before segment seg
plays, to follow the speech through the text.

trace and mark have defaults that ignore them, so a sink that only wants
samples implements sample alone.

## 6. SAYING PHONES DIRECTLY
Speaker::sentence skips the text front end and says phone tokens: a word
boundary, the word's phones, then an end mark. phone_token turns a phone
number (list below) into its token, with primary stress on a vowel. The
word texts may be &str or String:

    use glottis::{Speaker, TOKEN_CW, TOKEN_PERIOD, phone_token};

    let mut sp = Speaker::new();
    let aa = phone_token(1).unwrap();
    let Ok(()) = block_on(async {
        sp.sentence(&[TOKEN_CW, aa, TOKEN_PERIOD], &["ah"], &mut out).await?;
        sp.finish(&mut out).await
    });

Boundary and punctuation tokens (use these directly, not through phone_token):

    TOKEN_CW      content word boundary     TOKEN_QMARK  question mark
    TOKEN_COMMA   comma                     TOKEN_BANG   exclamation point
    TOKEN_PERIOD  period                    TOKEN_FW     function word boundary

Phone numbers for phone_token:

     1 aa    12 dh    23 k     34 s
     2 ae    13 eh    24 l     35 sh
     3 ah    14 er    25 lx    36 t
     4 ao    15 ey    26 m     37 th
     5 aw    16 f     27 n     38 uh
     6 ax    17 g     28 ng    39 uw
     7 axr   18 hh    29 ow    40 v
     8 ay    19 ih    30 oy    41 w
     9 b     20 ix    31 p     42 y
    10 ch    21 iy    32 r     43 z
    11 d     22 jh    33 rx    44 zh

And for Spanish, where the vowels keep their quality however short they are
and pp, tt and kk have no puff of air after them:

    45 bh (soft b)    57 a    60 o     63 tt
    46 gh (soft g)    58 e    61 u     64 kk
    47 dx (tapped r)  59 i    62 pp    65 rr (trilled r)

The synthesizer makes a few more phones itself: 48 axp and
49 ixp (phrase-final releases) and 56 pau (pause). They have no token, so
phone_token returns None for them, as it does for 0.

## 7. SINGING
Singer sings notes with the same voices. Each Note has a MIDI key (60 is
middle C, 69 is A4 at 440 Hz), a length in ms and a lyric:

    a word        starts the word on this note, with its first syllable
    "-"           the word's next syllable, or its vowel held on a new
                  pitch once it has none left
    ""            a rest

    use glottis::{Note, Singer};

    let notes = [
        Note { key: 0,  ms: 300.0, lyric: "" },
        Note { key: 55, ms: 300.0, lyric: "happy" },
        Note { key: 55, ms: 150.0, lyric: "-" },
        Note { key: 57, ms: 450.0, lyric: "birthday" },
        Note { key: 55, ms: 450.0, lyric: "-" },
    ];
    let mut singer = Singer::new();
    singer.set_voice(glottis::VOICES[2]);
    singer.sing(&notes, &mut sink).await?;
    singer.finish(&mut sink).await?;

sing takes a SpeechSink, like Speaker::speak. A word with more syllables
than notes splits its last note among the rest.

Timing follows the notes to the sample: each vowel starts on its note, so
the consonants before it come in ahead of the beat, out of the note or rest
before. A passage should start with a rest to give its first consonants that
time. The output runs as long as the notes; finish adds the last 100 ms or
so of the voice dying away.

Pitch follows the keys whatever the voice: the voice changes only the
timbre. Each note glides from the last, scoops up after a rest, falls before
one, and gets vibrato when it is long. A held diphthong ("my", "go")
keeps its first vowel and glides to the second only at the end.

sing can be called again with the next passage; each call is sung as a
passage of its own.

The singer drifts a little like a person does: each syllable lands up to
20 ms early or late, each note up to a tenth of a semitone sharp or flat,
the pitch wanders slowly and the vibrato varies from note to note. The
passage still starts and ends on the beat, so a song never drifts from its
backing. singer.humanize sets how much (0 sings exactly as written, 1 is
the default) and singer.seed picks the take: the same seed always sings the
same way, so a song renders the same every time.

For an audio callback, or to start anywhere in a song, work the song out ahead
with singer.plan and sing it with a Player:

    use glottis::{Player, VOICES};

    let plan = singer.plan(&notes);      // allocates: do it on another thread
    let mut player = Player::new();
    player.set_voice(VOICES[2]);
    player.seek(&plan, 22050);           // one second in, at 22050 Hz
    let x = player.next(&plan);          // one sample, -1 to 1

A Player never allocates, and its voice can change at any sample. So can its
style: player.set_style(Style::Rap) raps the same plan, and
player.set_speed(1.2) goes through it faster at the same pitch, to follow a
tempo while it moves. plan.len() is its length in samples.

singer.syllables("morning") is 2: how many notes a lyric can be spread over.

singer.set_language(Language::Spanish) reads the lyrics as Spanish. Words in
one lyric share a syllable where their vowels meet: "te amo" is two (tea-mo),
but "te" and "amo" on notes of their own are three.

To rap the notes instead, set singer.style = Style::Rap. The timing stays
the same, but the pitch is spoken: the voice's own, with the ups and downs of
speech in place of the melody's. A rest ends a phrase.

## 8. WITHOUT THE STANDARD LIBRARY
The library is #![no_std] and uses alloc, so the program must provide a global
allocator. It does its arithmetic in f32; a CPU with a floating-point unit (a
Pentium, a Cortex-M4F, an ESP32) runs it well, one without one will be slow.

## 9. TRYING IT BY HAND
tts_demo speaks the text on the default output device (on Linux through aplay):

    cargo run --release --example tts_demo -- "this is an example sentence."

In Spanish:

    cargo run --release --example tts_demo -- --lang es "Hola, ¿cómo está usted?"

At 44100 Hz:

    cargo run --release --features rate-44100 --example tts_demo -- "this is an example sentence."

Options:
    --wav FILE        save the speech to a WAV file instead of playing it
    --voice N         voice 0 to 7
    --whisper         whisper instead of voicing (also with --sing)
    --rate R          speaking rate, 0.5 to 4.0 (default 1.0)
    --lang L          language of the text or song: en (default) or es, Spanish
    --16bit           with --wav, 16-bit samples instead of 32-bit float
    --text            print the normalized text instead of speaking
    --trace           print each word's and segment's plan
    --seg-dump FILE   write the segment index of every sample (32-bit)
    --phone N         say one phone, by its number in section 6
    --table FILE      use a formant table file instead of the built-in one
    --sing SCORE      sing notes instead of speaking: key:ms:lyric for a
                      note, r:ms for a rest, separated by spaces
    --rap             with --sing, rap the notes instead of singing them
    --humanize H      with --sing, how human the drift: 0 exact, 1 natural
                      (default), up to 4
    --seed N          with --sing, the take the drift follows (default 1)
    -h, --help        print the options

    cargo run --release --example tts_demo -- --voice 2 --sing "r:300 67:300:happy 67:150:- 69:450:birthday 67:450:- 72:450:to 71:900:you r:300"
