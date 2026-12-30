import erk

PAGE = """
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
"""


def mount(app):
    app.load_html(PAGE)
    out = app.query("#out")
    clicks = 0

    def sent(event):
        nonlocal clicks
        clicks += 1
        out.text = f"{clicks} kez gönderildi."

    app.query("#send").on("click", sent)


if __name__ == "__main__":
    with erk.App(width=360, height=160, title="Merhaba Erk") as app:
        mount(app)
        app.enable_devtools()  # F12
        app.run()
