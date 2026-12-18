# SPDX-License-Identifier: MIT
"""Rebuild the small keyword model. No recordings, downloads or network calls."""
from pathlib import Path
import random
import numpy as np
import torch
from torch import nn
from synth import speak

SIZE = 512 + 47 * 320
WORDS = ['Yantrik', 'Yan trick', 'Yawn trick', 'Yun trick', 'Yen trick', 'Yon trick', 'Yahn trick']
NEAR = ['tan trick', 'fan trick', 'one trick', 'new trick', 'young Rick', 'John Rick',
        'Janet', 'Patrick', 'Patrick Henry', 'one click', 'traffic', 'magic trick', 'magic',
        'tantric', 'electric', 'tricky', 'metric', 'Yankee', 'yellow', 'on track', 'train',
        'and Rick', 'your trip', 'Yvonne', 'ticket', 'country', 'yesterday', 'yonder',
        'your drink', 'you and me', 'yarn', 'yard', 'your tree', 'android', 'Andre',
        'my entry', 'your phone', 'wrong track', 'the answer', 'trick', 'yes', 'no',
        'thanks', 'stop', 'turn it on', 'turn it off', 'hey', 'nearby', 'cancel']
SAY = ['What will we have for dinner tonight?', 'When did she get there?',
       'Please tell me a story about the moon.', 'How is the weather today?',
       'The quick brown fox jumps over the lazy dog.', 'I need a new computer.',
       'Open my notes.', 'Read the next page.', 'Go to sleep.', 'Close the window.',
       'Set a timer for ten minutes.', 'What time is it?', 'Take a picture.',
       'People in the building use the side entrance.', 'That is a terrible idea.',
       'A picture is worth a thousand words.', 'Bring back that blue umbrella.',
       'We open the door at seven on Tuesday.', 'Show me my calendar.',
       'The train is leaving soon.', 'Do you have anything else to say?']
SAY += ['Walking through the market we found something new.', 'I know exactly what you mean.',
        'Behind the trees I can see the ocean.', 'I wonder if that would be better.',
        'Speak to an agent for more information.', 'How much does it cost to buy one?',
        'When the game ends he turns the television off.', 'The new film comes out next week.',
        'Trying to decide what we should do tomorrow.', 'Back to the studio for the headlines.',
        'Tell me what you know about the issue.', 'Can you repeat that please?',
        'Where have you been all this time?', 'They will be making another trip soon.',
        'The police report an accident on the main road.', 'Radio is a good way to learn.',
        'Why do we keep working late?', 'We only have another couple of days to go.',
        'Follow the yellow line until the end.', 'What an interesting lesson in history.',
        'There are tickets available at the door.', 'Find me a train to the airport.',
        'That is one tremendous result.', 'Will they make it this year?',
        'You have three new messages.', 'Thank you for watching the show.',
        'Have a great day and see you later.', 'Buy your tickets now.',
        'You can count on me to be there.', 'Read me the instructions.']
TEST = ['We are live from the stadium with the latest news.', 'He scored a hat trick again.',
        'Coming up after the break, a look ahead at tomorrow.', 'I think the answer is yes.',
        'Can you hand me the keys to the car?', 'Check the documents in the kitchen.',
        'Tonight on channel three, scientists track an electric storm.',
        'I got your message and will call back later.', 'One quick update from traffic.',
        'Please open the door.', 'The year went by so fast.', 'A little bit of everything.',
        'Enter your name.', 'Can we have a drink?', 'The new band is on tour.']
BINS = np.round(700 * (np.geomspace(1+80/700, 1+7300/700, 22)-1)*512/16000).astype(int)
SEED = 1786


def speed(x, scale):
    return np.interp(np.arange(0, len(x)-1, scale), np.arange(len(x)), x).astype('f')


def add(dst, src, at):
    start, end = max(0, at), min(len(dst), at+len(src))
    if end > start:
        dst[start:end] += src[start-at:end-at]


def clicks(x):
    for _ in range(random.randint(1, 7)):
        add(x, np.random.randn(640)*np.exp(-np.arange(640)/random.randint(20, 180)),
            random.randrange(len(x)))


def example(i, voices):
    choice = random.choice
    voice = choice(voices)
    x = np.zeros(SIZE, dtype='f')
    positive = i % 3 == 0
    if positive or i % 9 == 1:
        if random.random() < .4:
            onset = speak(voice, choice(['Yan','Yann','Yawn','Yen','Yun','Yon','Yang']))
            ending = speak(voice, choice(['trick','trik','trek','trick']))
            join = len(onset)-random.randint(80,900)
            word = np.zeros(join+len(ending),dtype='f')
            add(word,onset,0)
            add(word,ending*random.uniform(.58,1.2),join)
            word = speed(word, random.uniform(.48,.84)*len(word)/9600)
        else:
            word = speed(speak(voice, choice(WORDS+['Yantric','Yann trick','Yanntrick','Yan trek'])), random.uniform(.74,1.44))
        end = SIZE + (random.randint(-1150, 1600) if positive else random.randint(-8800, -4700))
        add(x, word, end-len(word))
        if random.random() < .65:
            add(x, speak(voice, choice(SAY)), end+random.randint(-200, 1200))
        if random.random() < .25:
            before = speak(voice, choice(SAY))
            add(x, before, end-len(word)-len(before)-random.randrange(1800))
    elif i % 9 in (2, 4, 5):
        word = speed(speak(voice, choice(NEAR)), random.uniform(.8, 1.3))
        add(x, word, SIZE - len(word) + random.randint(-3000, 2400))
    elif i % 9 == 7:
        clicks(x)
    else:
        phrase = speed(speak(voice, choice(SAY)), random.uniform(.8, 1.3))
        add(x, phrase, random.randint(-len(phrase)+1600, SIZE//3))
    # Early reflections, distance, noise, a second speaker, varied frequency response.
    if random.random() < .5:
        add(x, speak(choice(voices), choice(SAY))*random.uniform(.01, .22), -random.randrange(SIZE))
    if random.random() < .65:
        for _ in range(3):
            add(x, x*random.uniform(-.3, .4), random.randrange(40, 1050))
    x[1:] += x[:-1]*random.uniform(-.78, .99)
    x += np.random.randn(SIZE) * 10**random.uniform(-4, -1.25)
    return x, float(positive)


def features(pcm):
    bank = np.zeros((257, 20), dtype='f')
    for j, (a,b,c) in enumerate(zip(BINS, BINS[1:], BINS[2:])):
        bank[a:c,j] = np.interp(np.arange(a,c), [a,b,c], [0,1,0])
    frames = pcm.unfold(1, 512, 320)
    emph = torch.cat([frames[:,:,:1], frames[:,:,1:] - .96*frames[:,:,:-1]], -1)
    bins = torch.fft.rfft(emph*torch.hann_window(512,periodic=False)).abs().square()
    return ((bins @ torch.tensor(bank)).clamp_min(1e-12)).log()


def norm(x):
    return ((x-x.amax((1,2),keepdim=True)).clamp_min(-14)/7+1).transpose(1,2)


def train():
    random.seed(SEED)
    np.random.seed(SEED)
    torch.manual_seed(SEED)
    torch.set_num_threads(3)
    print('bins', BINS, flush=True)
    chunks = []
    for batch in range(500):
        rows, labels = zip(*(example(batch*144+i, ['slt','rms','awb','kal16']) for i in range(144)))
        chunks.append((features(torch.tensor(np.stack(rows))),torch.tensor(labels)))
        if batch % 30 == 0:
            print('generated',batch*144,flush=True)
    x = torch.cat([x for x,_ in chunks])
    y = torch.cat([y for _,y in chunks])
    model = nn.Sequential(nn.Conv1d(20,16,5,2),nn.ReLU(),nn.Conv1d(16,24,3,2),nn.ReLU(),
                          nn.Flatten(),nn.Linear(240,24),nn.ReLU(),nn.Dropout(.15),nn.Linear(24,1))
    opt = torch.optim.AdamW(model.parameters(),lr=.003)
    for epoch in range(36):
        if epoch in [22,30]:
            opt.param_groups[0]["lr"] *= .4
        total = 0
        for ix in torch.randperm(len(y)).split(144):
            # A smooth random microphone response, vocal tract length and time jitter.
            z = x[ix].unsqueeze(1)
            theta = torch.eye(2,3).repeat(len(ix),1,1)
            theta[:,0,0] += torch.rand(len(ix))*.22-.11
            theta[:,0,2] += torch.rand(len(ix))*.13-.065
            theta[:,1,0] += torch.rand(len(ix))*.06-.03
            grid = nn.functional.affine_grid(theta,z.shape,align_corners=False)
            z = nn.functional.grid_sample(z,grid,padding_mode='border',align_corners=False)[:,0]
            z += torch.randn(len(ix),1,20)*.86
            z += torch.linspace(-1,1,20)*torch.randn(len(ix),1,1)*1.7
            logits = model(norm(z)).flatten()
            loss = nn.functional.binary_cross_entropy_with_logits(logits,y[ix])
            opt.zero_grad()
            loss.backward()
            opt.step()
            total += loss.item()
        print('epoch',epoch,'loss',total/500,flush=True)
    model.eval()
    with Path('yantrik.f32').open('wb') as out:
        for tensor in model.parameters():
            tensor.detach().numpy().astype('<f4').tofile(out)
    return model


if __name__ == '__main__':
    train()
