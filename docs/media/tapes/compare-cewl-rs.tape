# cewl-rs on the fixture site, for the comparison in the README.
set cols 76
set rows 24
set title "cewl-rs"
env PATH=$CEWL_DEMO/bin:$PATH
env TZ=UTC
env PS1=\[\e[38;2;122;162;247m\]~/wordlists\[\e[0m\] \[\e[38;2;187;154;247m\]❯ \[\e[0m\]
cleanup docs/media/demo.sh clean
sh docs/media/demo.sh setup

cd $CEWL_DEMO/work
spawn exec bash --norc --noprofile -i
sleep 1
type "cewl-rs -d 2 -c --ignore-robots --attrs http://127.0.0.1:8000/ | head -17"
enter
wait "❯[^❯]+❯" 60
sleep 2
snapshot docs/images/compare-cewl-rs.png trim
