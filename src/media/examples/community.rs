//! Reuse actual room, queue and share controls with fictional local data.
//! The preview has no account, socket, picker, capture devices or file choices.
use super::*;
impl Gallery {
    pub(super) fn community(&mut self, name: &str) {
        let channel = json!({"id":5,"code":"ac000002","name":if name=="calendar"{"meetups"}else{"ideas"},
            "is_calendar":name=="calendar","is_forum":name!="calendar","forum_votes":2,"forum_tags":[{"name":"Co-op"},{"name":"Builds"},{"name":"Meetups"}]});
        self.app = App {
            connected: true,
            active: channel.clone(),
            channels: vec![channel],
            identity: json!({"id":1,"username":"Robin"}),
            ..Default::default()
        };
        self.app.nav.members = Some(false);
        self.app.nav.folded = true;
        if name == "calendar" {
            self.app.example_calendar();
            return;
        }
        for (n, (author, title, body, tag, likes, count)) in [
            (
                "Robin",
                "Show us your base",
                "How have you set up your workshop? I need a little inspiration.",
                "Builds",
                8,
                4,
            ),
            (
                "Kai",
                "Sunday afternoon plans",
                "A few of us are meeting up for a walk by the river. Who’s free?",
                "Meetups",
                5,
                3,
            ),
            (
                "Nina",
                "Looking for a builder",
                "We have a spare place in our group for the weekend.",
                "Builds",
                11,
                6,
            ),
            (
                "Alex",
                "Which map should we try next?",
                "I’m torn between the islands and the highlands.",
                "Co-op",
                16,
                8,
            ),
            (
                "Sam",
                "Co-op night on Friday",
                "Let’s start a new world together. Does seven work for everyone?",
                "Co-op",
                9,
                3,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            self.app.messages.push(json!({"id":n+10,"user_id":n+1,"username":author,"title":title,
                "content":body,"tags":[tag],"votes":{"likes":likes,"dislikes":0},
                "created_at":"2026-03-12 18:00:00","thread":{"count":count,"lastReplyId":30+n,"newCount":if n==4{2}else{0}}}));
        }
        if name == "topic" {
            let root = self.app.messages[4].clone();
            self.app.open_thread(&root, None);
            self.app.packet("thread-messages",&json!({"parentId":14,"messages":[
                {"id":32,"thread_id":14,"username":"Nina","user_id":3,"content":"I’m in. I can host this time.","created_at":"2026-03-12 18:03:00"},
                {"id":33,"thread_id":14,"username":"Kai","user_id":2,"content":"Seven works for me too.","created_at":"2026-03-12 18:07:00"},
                {"id":34,"thread_id":14,"username":"Alex","user_id":4,"content":"Is there space for one more?","created_at":"2026-03-12 18:12:00"}
            ]}));
        }
    }
}
