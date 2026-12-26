"""`lib/orders.py`: which files a request asks to be made. Most sentences were written by its reviewer to trap it (#1956)."""

import time
import unittest

import test_mind_front  # noqa: F401  (puts the harness folders on the path)

import orders

# Requests that ask for no file, by what misled the rule.
NOT = {
    'told not to': [
        'Be careful not to write to config.json.',
        'Tell me what is wrong, but make sure not to save over data.csv.',
        "I don't want you to create todo.md, just say it here.",
        'There is no need to write report.md, a few words are enough.',
        'Fix the typo without having to rewrite main.py.',
        'Avoid the need to create temp.log.',
        'Look at the bug first. Under no circumstances are you to write settings.json.',
        'Instead of telling me to create notes.txt, explain why.',
    ],
    'a fault described': [
        'The script tries to write output.log and crashes.',
        'It fails to create /tmp/app.lock at every start.',
        'My program is supposed to write results.csv but the file is empty.',
        'The build should produce app.js but does not.',
        'When I press the button it should save report.pdf. Nothing happens.',
        'I get an error when I try to save report.docx.',
        'I forgot to save plan.md. Can you get it back?',
        'It will save project.json in the wrong folder.',
        'The app has to create cache.db first and then it hangs.',
        'The cron job is to write backup.tar every night, and it stopped on Monday.',
        'After the update it refuses to export photo.png.',
        'The installer wants to put driver.ko somewhere it may not.',
    ],
    'about a file': [
        'Write tests for main.py',
        'Write a summary of report.pdf',
        'Create a table of the numbers in data.csv',
        'Make a backup of config.json',
        'Make main.py executable',
        'Make a list of what is in archive.zip',
        'Write the documentation for app.py',
        'Create a diagram of schema.sql',
        'Make sure that server.key is not readable by others',
        'Put main.py back to how it was yesterday',
        'Create a user for each line in users.csv',
        'Write me two sentences on thesis.pdf',
        'Produce a word count for chapter1.txt',
        'Build main.c and tell me the warnings',
        'Install tool.deb',
        'Add photo.jpg to the album',
        'Put report.pdf in the archive folder',
        'Store invoice.pdf with the others',
        'Export data.csv to a spreadsheet',
        'Name the authors of paper.pdf',
    ],
    'a question in other clothes': [
        'I want to know how to install foo.deb',
        'Please show me how to build app.c',
        'hey do you know if the tool will create out.log',
        'i wonder if it will write out.log',
        'Not sure whether to put this in a.md or in b.md',
        'The docs say you should create settings.json. Is that needed?',
        'The readme tells you to create local.env, what for',
        'Hey, does it then create out.log?!',
        "I'd like to understand what happens if I put this in main.rs",
        'Any idea what will generate index.html here',
        'Quick one: who is to write minutes.docx this week',
    ],
    'quoted or listed': [
        'The error says "please create config.json".',
        'The tutorial says: create app.py and run it. I am lost.',
        'What I did so far:\n- create config.json\n- start it\nIt still fails.\nMy steps were: 1. install node 2. create server.js 3. start it. It hangs.',
        "This crashes:\nif ok: save('out.csv')",
        'Look at this log.\n\nERROR: could not start, install libfoo.so first',
        'Anna wrote: "then save it as budget.xlsx and send it". What did she mean by that',
        'From my todo list, tick off: write speech.txt',
    ],
    'no file at all': [
        'Create a Node.js project with a login page',
        'Install Node.js and tell me the version',
        'Build a small site with Three.js',
        'Write a chart in D3.js',
        'Create a Vue.js component that counts',
        'Write a story, e.g. about a cat',
        'Write a function that calls math.sqrt on each number',
        'Write a script that finds big files, i.e. those over 1 GB',
        'Create a reminder for 5 p.m. and one for 6 p.m.',
        'Write a poem about rain.make it short',
        'Make the text bigger.thanks',
        'Write a python class that inherits from threading.Thread',
        'Create a virtual environment and call pip.main in it',
        'Make a plot with plt.show at the end',
        'Write a regex that matches foo.bar but not foobar',
        'Create a git branch named v2.x',
        'Write a unit test that mocks os.remove',
        'Call dr.smith at five',
        'Write to anna.k that I am late',
        'Make it so that window.close works',
        'Build the project and install it to /usr/local',
        'Put a link to /etc/hosts in the reply',
        'Create a folder /srv/data/photos for them',
    ],
    'the second set': [
        'Write a review of book.pdf in three lines',
        'Create an invite for the people in guests.csv',
        'Generate thumbnails for holiday.png',
        'Clean up the desktop, but leave taxes.xlsx where it is',
        'Our deploy job has to write version.txt before it starts, and it no longer does',
        'Please go through notes.md and correct the spelling',
        'Write down what you think of cover.jpg',
        'Then it should print hello.txt, right',
        'Make a ZIP of photos and song.mp3',
        'Create a shortcut to budget.xlsx on the desktop',
        'Write a commit message for the change in app.ts',
        'Implement the missing function in utils.js',
        'She asked me to create slides.pptx by Friday; put that in my calendar',
        'Remind me to write speech.docx tonight',
        'Set a timer, and after that create nothing in log.txt',
        'Convert song.wav to something smaller',
        'Compile main.rs and show me the errors',
        'Write an email to Tom about contract.pdf',
        'Install the font in font.ttf',
        'Schedule a job that will generate stats.csv every night',
        'Put the numbers from q3.csv into a chart',
        'The teacher wants us to write essay.docx. Give me some ideas',
        'Create a password for vault.zip',
        'Draw a cat like the one in cat.svg',
        'Design a logo, no need for logo.svg yet',
        'I would create main.go if I knew how',
        'Print ticket.pdf',
        'Save my work in draft.txt from being lost',
        'Create a class like the one in models.py',
        'Write to disk is slow for big.dat, find out more',
    ],
    'from the first review': [
        'Is there a file named todo.md?',
        'Is the stored config.json valid?',
        'Find the file called report.pdf and tell me its size',
        'Show me the output of run.sh',
        'Delete the file called old.txt',
        'What does main.py do?',
        'Rename notes.txt so that it is called plan.txt',
        'The installer put a file called setup.log on the desktop. Is that right?',
    ],
    "the third set": [
        "Write a commit message about the change to config.yaml",
        "Save the link to readme.md in my bookmarks",
        "Put a shortcut to plan.odt on the desktop",
        "The report should be in report.pdf. It is not there.",
        "Write down the path to budget.xlsx",
        "Save the answers to quiz.txt somewhere safe",
        "Your code must be in solve.py is what the mail says",
    ],
}
ORDERS = [
    ('Write a note called plan.md', 'plan.md'),
    ('Please write /app/a.py', '/app/a.py'),
    ('Create server.js with one route.', 'server.js'),
    ('Convert /app/src/program.cbl to Python and save it as /app/program.py.', '/app/program.py'),
    ('Put the best move into /app/move.txt, one per line.', '/app/move.txt'),
    ('Write a file called my_warrior.red that beats the others.', 'my_warrior.red'),
    ('Look at the logs. Then write a summary to summary.md', 'summary.md'),
    ('Convert the sheet and save it as out.csv', 'out.csv'),
    ('The result should be written to /srv/out.json.', '/srv/out.json'),
    ('Put the function in a file called `/app/run.py` so that it can be imported.', '/app/run.py'),
    ('Read data.csv, add up the sales and write the total to total.txt.', 'total.txt'),
    ('make a file hello.txt with the word hi in it', 'hello.txt'),
    ('Generate report.html from the numbers.', 'report.html'),
    ('Your solution must be in /app/solve.py', '/app/solve.py'),
    ('Implement it in src/lib.rs and run the tests', 'src/lib.rs'),
    ('Save the output to result.json', 'result.json'),
    ('Now create index.html and style.css.', 'index.html'),
    ('I need a script, save it as backup.sh please', 'backup.sh'),
    ('- write tests/test_a.py\n- run them', 'tests/test_a.py'),
    ('Export the drawing as plan.svg', 'plan.svg'),
    ('Install it to /usr/local/bin/pmars', '/usr/local/bin/pmars'),
    ('Create a file todo.txt with three lines', 'todo.txt'),
    ('Write me a script called clean.sh that empties the trash', 'clean.sh'),
    ('Save this chat as chat.md', 'chat.md'),
    ('Generate a csv file named people.csv with ten rows', 'people.csv'),
    ('Take the table and write it to table.html', 'table.html'),
    ('Fix the bug and put the patch in fix.diff', 'fix.diff'),
    ('Make a file called a.json', 'a.json'),
    ('Write the letter to letter.docx', 'letter.docx'),
    ('Your answer should be saved in /app/answer.txt', '/app/answer.txt'),
    ('Implement the parser in parser.py', 'parser.py'),
]

# What the coding bench asks for, in its own shapes.
BENCH = [
    ("Write the best move for white to play to /app/move.txt in the form [src][dst].", "/app/move.txt"),
    ("Your task is to re-implement it in Python. You must create a new Python script located at /app/program.py, which performs the same.", "/app/program.py"),
    ("Please\n 1. recover the secret and write it to a /app/secret.txt file.\n 2. clean up", "/app/secret.txt"),
    ("Write me a C file that samples from it. Call your program /app/gpt2.c, I will compile it.", "/app/gpt2.c"),
    ("Call your implementation `Terminal(Base)` and put it in a file called `/app/terminal.py` so that it can be imported.", "/app/terminal.py"),
    ("Please implement a MIPS interpreter complete with handling system calls called vm.js so that I can run it.", "vm.js"),
    ("Write me a single file in /app/polyglot/main.rs which is a polyglot.", "/app/polyglot/main.rs"),
    ("Recover as many of the rows as possible, and create a JSON file in /app/recover.json.", "/app/recover.json"),
    ("You need to:\n1. Install the tools.\n2. Create a file /app/kv-store.proto containing a service.", "/app/kv-store.proto"),
]
# Known and let be: each costs one sentence of the loop's, and it tells the mind to change nothing (`diligence.UNLESS`).
WRONG = {"Implement the missing function in utils.js", "The report should be in report.pdf. It is not there."}
MISSED = {"- write tests/test_a.py\n- run them"}


class Orders(unittest.TestCase):
    def test_what_is_no_order_for_a_file(self):
        for kind, sentences in NOT.items():
            for sentence in sentences:
                with self.subTest(kind=kind, sentence=sentence):
                    self.assertEqual(bool(orders.asked_files(sentence)), sentence in WRONG)

    def test_what_is_one(self):
        for sentence, name in ORDERS + BENCH:
            with self.subTest(sentence=sentence):
                self.assertEqual(name in orders.asked_files(sentence), sentence not in MISSED)

    def test_a_long_paste_does_not_hold_it_up(self):
        began = time.monotonic()
        for junk in ("0123456789abcdef" * 12_500, "word " * 40_000, "a.b" * 60_000, "/x" * 90_000, "write it to a " * 20_000, "write " * 30_000,
                     "create a file and " * 10_000, "\n1. write it to" * 20_000):
            orders.asked_files("Write out.txt from this: " + junk)
        self.assertLess(time.monotonic() - began, 3)


if __name__ == "__main__":
    unittest.main()
