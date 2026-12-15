# Crawl the fixture site: word counts, the crawl log, emails and filters.
set cols 92
set rows 30
set title "cewl-rs"
output docs/videos/demo.mp4
gif docs/images/demo.gif 0 40
env PATH=$CEWL_DEMO/bin:$PATH
env TZ=UTC
env PS1=\[\e[38;2;122;162;247m\]~/wordlists\[\e[0m\] \[\e[38;2;187;154;247m\]❯ \[\e[0m\]
cleanup docs/media/demo.sh clean
sh docs/media/demo.sh setup

cd $CEWL_DEMO/work
spawn exec bash --norc --noprofile -i
sleep 1
type "cewl-rs -d 2 -c http://127.0.0.1:8000/ | head -16"
enter
wait "from, 2" 30
sleep 3.5
snapshot docs/images/crawl.png trim
type "clear; cewl-rs -v -d 2 -w words.txt http://127.0.0.1:8000/"
enter
wait "unique words" 30
sleep 4.5
snapshot docs/images/verbose.png trim
type "clear; cewl-rs -e -w words.txt http://127.0.0.1:8000/"
enter
wait "wholesale@" 30
sleep 3
snapshot docs/images/emails.png trim
type "clear; cewl-rs -d 1 -m 6 --lowercase http://127.0.0.1:8000/ | head -8"
enter
wait "ethiopia" 30
sleep 3.5
type "clear; cewl-rs -d 0 -g 2 -c http://127.0.0.1:8000/ | tail -6"
enter
wait "東京 About" 30
sleep 4
