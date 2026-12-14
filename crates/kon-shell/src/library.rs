//! In-memory book catalogue for the KontikiOS shell.
//!
//! The prototype stores plain-text excerpts and metadata. It deliberately has
//! no EPUB or PDF parser; a future format crate would feed text and metadata
//! into the same model.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub format: String,
    pub content: String,
}

impl Book {
    pub fn new(
        title: impl Into<String>,
        author: impl Into<String>,
        format: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            author: author.into(),
            format: format.into(),
            content: content.into(),
        }
    }
}

/// Book metadata, reading progress and recently-opened ordering.
#[derive(Debug, Clone)]
pub struct Library {
    books: Vec<Book>,
    progress: Vec<f32>,
    recent: Vec<usize>,
}

impl Library {
    pub fn new(books: Vec<Book>) -> Self {
        let progress = vec![0.0; books.len()];
        Self {
            books,
            progress,
            recent: Vec::new(),
        }
    }

    pub fn with_progress(mut self, progress: Vec<f32>) -> Self {
        for (index, value) in progress.into_iter().enumerate() {
            if index < self.progress.len() {
                self.progress[index] = value.clamp(0.0, 1.0);
            }
        }
        self
    }

    pub fn with_recent(mut self, recent: Vec<usize>) -> Self {
        let mut seen = Vec::new();
        for index in recent {
            if index < self.books.len() && !seen.contains(&index) {
                seen.push(index);
            }
        }
        self.recent = seen;
        self
    }

    pub fn books(&self) -> &[Book] {
        &self.books
    }

    pub fn len(&self) -> usize {
        self.books.len()
    }

    pub fn is_empty(&self) -> bool {
        self.books.is_empty()
    }

    pub fn book(&self, index: usize) -> Option<&Book> {
        self.books.get(index)
    }

    pub fn progress(&self, index: usize) -> f32 {
        self.progress.get(index).copied().unwrap_or(0.0)
    }

    pub fn recent(&self) -> &[usize] {
        &self.recent
    }

    pub fn continue_reading(&self) -> Option<usize> {
        self.recent
            .first()
            .copied()
            .or_else(|| (!self.books.is_empty()).then_some(0))
    }

    pub fn open(&mut self, index: usize) -> bool {
        if index >= self.books.len() {
            return false;
        }
        self.recent.retain(|known| *known != index);
        self.recent.insert(0, index);
        self.recent.truncate(4);
        true
    }

    pub fn set_progress(&mut self, index: usize, progress: f32) {
        if let Some(slot) = self.progress.get_mut(index) {
            *slot = progress.clamp(0.0, 1.0);
        }
    }
}

pub fn demo_library() -> Library {
    let books = vec![
        Book::new(
            "Евгений Онегин",
            "Александр Пушкин",
            "TXT · sample",
            "Мой дядя самых честных правил,\n\
             Когда не в шутку занемог,\n\
             Он уважать себя заставил\n\
             И лучше выдумать не мог.\n\
             Его пример другим наука;\n\
             Но, боже мой, какая скука\n\
             С больным сидеть и день и ночь,\n\
             Не отходя ни шагу прочь!\n\
             Какое низкое коварство\n\
             Полуживого забавлять,\n\
             Ему подушки поправлять,\n\
             Печально подносить лекарство,\n\
             Вздыхать и думать про себя:\n\
             Когда же чёрт возьмёт тебя!\n\n\
             Так думал молодой повеса,\n\
             Летя в пыли на почтовых,\n\
             Всевышней волею Зевеса\n\
             Наследник всех своих родных.\n\n\
             Друзья Людмилы и Руслана!\n\
             С героем моего романа\n\
             Без предисловий, сей же час\n\
             Позвольте познакомить вас:\n\
             Онегин, добрый мой приятель,\n\
             Родился на брегах Невы,\n\
             Где, может быть, родились вы\n\
             Или блистали, мой читатель;\n\
             Там некогда гулял и я:\n\
             Но вреден север для меня.",
        ),
        Book::new(
            "Война и мир",
            "Лев Толстой",
            "TXT · sample",
            "— Ну, князь, Генуя и Лукка стали не больше как поместьями фамилии Бонапарте. Нет, я вас предупреждаю, если вы мне не скажете, что у нас война, если вы ещё позволите себе защищать все гадости, все ужасы этого антихриста, — я вас больше не знаю.\n\n\
             Анна Павловна вздохнула, закрыла глаза и, как бы утомлённая, улыбнулась. Князь Василий говорил всегда лениво, как актёр говорит роль старой пьесы. Анна Павловна Шерер, напротив, несмотря на свои сорок лет, была преисполнена оживления и порывов.\n\n\
             Быть энтузиасткой сделалось её общественным положением, и иногда, когда ей даже того не хотелось, она, чтобы не обмануть ожиданий людей, знавших её, делалась энтузиасткой.",
        ),
        Book::new(
            "Анна Каренина",
            "Лев Толстой",
            "TXT · sample",
            "Все счастливые семьи похожи друг на друга, каждая несчастливая семья несчастлива по-своему.\n\n\
             Всё смешалось в доме Облонских. Жена узнала, что муж был в связи с бывшею в их доме француженкою-гувернанткой, и объявила мужу, что не может жить с ним в одном доме. Положение это продолжалось уже третий день и мучительно чувствовалось и самими супругами, и всеми членами семьи, и домочадцами.\n\n\
             Все члены семьи и домочадцы чувствовали, что нет смысла в их сожительстве и что на каждом постоялом дворе случайно сошедшиеся люди более связаны между собой, чем они, члены семьи и домочадцы Облонских.",
        ),
        Book::new(
            "Сказка о царе Салтане",
            "Александр Пушкин",
            "TXT · sample",
            "Три девицы под окном\n\
             Пряли поздно вечерком.\n\n\
             «Кабы я была царица, —\n\
             Говорит одна девица, —\n\
             То на весь крещёный мир\n\
             Приготовила б я пир».\n\n\
             «Кабы я была царица, —\n\
             Говорит её сестрица, —\n\
             То на весь бы мир одна\n\
             Наткала я полотна».\n\n\
             «Кабы я была царица, —\n\
             Третья молвила сестрица, —\n\
             Я б для батюшки-царя\n\
             Родила богатыря».\n\n\
             Только вымолвить успела,\n\
             Дверь тихонько заскрыпела,\n\
             И в светлицу входит царь,\n\
             Стороны той государь.",
        ),
        Book::new(
            "The Quiet Screen",
            "KontikiOS Notes",
            "TXT · sample",
            "A reader is not a window onto a glowing feed. It is a page that stays still while attention moves. On an E-Ink panel the image is already printed; the computer only asks the ink to change when something has actually changed.\n\n\
             KontikiOS treats that distinction as an architectural rule. Applications do not run an animation loop. They receive a touch, decide what changed, draw only the dirty rectangle, and state whether the panel should do a small local update or a full refresh.\n\n\
             Partial refresh is a budget, not a promise. A panel may promote a partial request to a full one, limit the number of regions, or require alignment. The HAL exposes the intent and the damage; the backend remains in charge of the physical contract.",
        ),
    ];
    Library::new(books)
        .with_progress(vec![0.34, 0.0, 0.18, 0.0, 0.0])
        .with_recent(vec![0, 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_moves_a_book_to_the_front_of_recent() {
        let mut library = demo_library();
        assert_eq!(library.continue_reading(), Some(0));
        assert!(library.open(2));
        assert_eq!(library.recent()[0], 2);
        assert_eq!(library.recent().iter().filter(|id| **id == 2).count(), 1);
        assert!(!library.open(99));
    }

    #[test]
    fn progress_is_clamped() {
        let mut library = demo_library();
        library.set_progress(0, 1.5);
        assert_eq!(library.progress(0), 1.0);
        library.set_progress(0, -1.0);
        assert_eq!(library.progress(0), 0.0);
    }
}
